// SPDX-License-Identifier: AGPL-3.0-only

//! Deterministic scheduling decisions over compiled catalogs and pinned input snapshots.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, CodeStr, Outcome, Record, VocabularyToken};
use actingcommand_selection_policy::{
    Candidate, CollectedVerdict, ScalarValue, SelectionFactEntry, SelectionFactSnapshot,
    SelectionPolicy, UnknownInput, UnknownReason, ValueRef,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::codes::{
    DecisionStateToken, EligibilityToken, FactTimeProblem, PolicyCode, PolicyInput,
    PolicyInputProblem, SchedulingRulePolicyCode,
};
use crate::remedy::ProviderView;
use crate::resource_targets::{InstanceTargetPolicy, TargetEffect, TargetPolicyState};
use crate::{
    ActivityProfile, ClockSchedule, ClockSource, Comparison, CompiledCatalog, FactComparand,
    FactReference, FactScalar, FactUnknownRule, FactValue, LoadProfile, MAX_PRIORITY_OFFSET_MILLI,
    MAX_TEXT_BYTES, ManualOffset, MissedSlotRule, ObservationRef, PoolCapacity, PoolProjection,
    PoolSpec, PredicateSpec, PrioritySelection, ProjectionComparand, RecordNeeds, RemedyPlan,
    ResourceEffectSpec, ScopeSelector, TargetMode, TaskSpec, TaskTerminalState, TimelineEvent,
};

// Workflow #386 SR-4a1 (SCH-M §3.2 D-1, D-6): the pure blackout and day-boundary judgements.
mod blackout;
mod chain_handover;
// SCH-M ED-1 (Workflow #405; SCH-M §3.4 D-12): the expected duration E.
mod expected_runtime;
mod fact_refresh;
// Workflow #386 SR-2b-2: the owed reruns an evaluation reads.
mod rerun;
// SS-2 (register §1.222; Alice's ruling 104 points 2, 4 and 5): chain inheritance and the
// tie-break.
mod tie_break;
// SS-2b (register §1.225; Alice's ruling 104 point 3 and ruling 116): the net benefit of a judged
// candidate within its tier.
mod benefit;
// SS-4 (register §1.231; design rd-1029/design-sch-state.md §4.7; Alice's ruling 105 A): the
// no-progress guard.
mod no_progress;
// SS-2f (register §1.288; Alice's answer K2 to question 137): the business tier's turns across
// instances.
mod turns;
// SS-2h (register §1.289; Alice's ruling 138 and her answers 172 A and 173 of 11-09): a pool's two
// lines and the capped spending order inside the scheduler.
mod capped;
// #428 SCHED-C1f1 (register §1.303): a run's consumption read from a fact, resolved once per
// evaluation and instance, and read by every reader of a consumption.
mod consumption;
// Workflow #437 ORD-1b (register §1.352): the selection among the members of one device.
mod device_order;
// #455 RR3e (register §1.560): the reading a run left owed to the task that reads a list.
mod list_reading;
// #506 S3 (register §1.565): whether anything of the evaluation bounds what a dispatch may spend.
mod spend_bounded;
// Workflow #522 BOOK-B4a-2: what the host gives of its instances' resource books, and how a key
// with a row is read.
mod books;
// Workflow #522 BOOK-B4b-3: the runs told their turns that a key's row already holds.
mod covered;
// Workflow #522 BOOK-B4b, the chain's head: whether a chain's head only hands a key on to the steps after
// it. The host asks at a run's end; no evaluation reads it.
mod chain_steps;

use benefit::KnownBenefit;
pub(crate) use benefit::manual_request;
pub use blackout::{
    Blackout, BlackoutEntry, BlackoutSources, BlackoutWindow, DayBoundaryDeferral, blackout_at,
    day_boundary_fit, next_blackout_start,
};
use books::with_book_keys;
pub use books::{GivenBook, GivenBookState, GivenBooks};
pub(crate) use books::{LiftingReads, with_amount_source, with_gain_unread};
pub use capped::{
    CappedMemory, CappedRestore, CappedStateProblem, InstanceLineSet, InstancePoolLines,
    KeptConsumer, KeptEpisode, KeptMember, KeptRound, instance_valued_pool_ids,
};
pub use chain_handover::{ChainEntryHolds, ChainHandoverInputs, RestingPage};
pub use chain_steps::{ChainStep, chain_head_hands_on};
pub(crate) use consumption::{
    Amounts, ConsumptionAmounts, resolve as resolve_consumptions, with_values,
};
use covered::{CoveringRow, NotedRun};
pub(crate) use expected_runtime::snapshot_expected_runtime;
pub use expected_runtime::{
    ExpectedRuntime, ExpectedRuntimeSettings, ExpectedRuntimeSource, MAX_EXPECTED_RUNTIME_RUNS,
    expected_runtime,
};
use fact_refresh::{AffectedCandidate, RefreshGate, RefreshKey};
pub use fact_refresh::{
    FACT_REFRESH_EXPECTED_DURATION_MS, FACT_REFRESH_OPERATION_ID, FACT_REFRESH_PROCEDURE_REF,
    FACT_REFRESH_TASK_ID, FactRefreshInputs, FactRefreshReader, FactRefreshSettings, IdleClosed,
    InstanceHold, RefreshRun, fact_refresh_task,
};
use list_reading::{ListWaits, OwedListReadings};
use no_progress::Decision as NoProgressDecision;
pub use no_progress::{
    BasisReading, MAX_NO_PROGRESS_BASIS_KEYS, NoProgressBasis, NoProgressGuard, NoProgressGuards,
    NoProgressMemory,
};
pub use rerun::{OwedRerun, OwedReruns};
use tie_break::TieKey;
use turns::InstanceTurns;

pub const MAX_EVALUATION_FACTS: usize = 16_384;
pub const MAX_EVALUATION_OUTCOMES: usize = 16_384;
pub const MAX_EVALUATION_TASK_STATES: usize = 8_192;
pub const MAX_EVALUATION_INSTANCES: usize = 1_024;
pub const MAX_EVALUATION_POOLS: usize = 4_096;
pub const MAX_EVALUATION_HOSTS: usize = 1_024;
pub const MAX_EVALUATION_PRIORITY_OFFSETS: usize = 16_384;
/// The rows of a record list the evaluation's input may hold, the policy's own bound, and the
/// catalog schema's `maxItems` of a predicate's `record_list` value. Workflow #428 S168-LB1a
/// (since 0.12.55; `contracts/scheduling/README.md`, "Record lists and the projection"): it stays
/// 256 while the fact store holds record lists of up to 1024 rows; the Runtime's projection leaves
/// a longer record out ([`LeftOutFacts`]), so an input that holds one is still refused whole.
pub const MAX_OBSERVED_RECORD_LIST_ROWS: usize = 256;
/// Longest last-run duration accepted as evaluation input: one day.
pub const MAX_TASK_LAST_DURATION_MS: u64 = 86_400_000;
/// Longest failure streak accepted as evaluation input.
pub const MAX_TASK_FAILURE_STREAK: u16 = 10_000;
/// Aging contributes at most this much urgency to the utility term.
const MAX_AGING_URGENCY_MILLI: u64 = 1_000;
/// Fewer Eligible candidates than this fall back to the absolute thresholds.
const MIN_PERCENTILE_CANDIDATES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedFact {
    pub scope: ScopeSelector,
    pub fact_key: String,
    pub value: FactValue,
    pub observed_at_unix_ms: u64,
    #[serde(default)]
    pub expires_at_unix_ms: Option<u64>,
    #[serde(default = "default_fact_confidence_milli")]
    pub confidence_milli: u16,
}

const fn default_fact_confidence_milli() -> u16 {
    1_000
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedOutcome {
    pub task_id: String,
    pub instance_id: String,
    pub outcome_key: String,
    pub value: FactValue,
    pub observed_at_unix_ms: u64,
    #[serde(default)]
    pub expires_at_unix_ms: Option<u64>,
    /// The admitted activity window, projected from the settled run's ledger facts.
    #[serde(default)]
    pub activity_window_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompletedActivityWindow {
    pub window_id: String,
    pub completed_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRuntimeSnapshot {
    pub task_id: String,
    pub instance_id: String,
    pub last_dispatched_unix_ms: Option<u64>,
    pub eligible_since_unix_ms: Option<u64>,
    pub terminal_state: Option<TaskTerminalState>,
    /// Settled execution evidence, including tasks with no mapped outcome consumer.
    #[serde(default)]
    pub completed_window: Option<CompletedActivityWindow>,
    /// Wall-clock duration of the last settled run; replaces the declared duration as cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
    /// Consecutive failed runs since the last success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_streak: Option<u16>,
    /// SCH-M ED-1 (§3.4 D-12, D-15): the expected duration E of the pair, from the instance's
    /// samples of the task's package (`expected_runtime`); absent, the declared value applies.
    /// It replaces the declared value as the dispatch's duration and as the cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_runtime_ms: Option<u64>,
    /// SCH-M ED-1: how many samples E is the mean of; absent with `expected_runtime_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_runtime_runs: Option<u8>,
    /// #477 CK-2 (register §1.516; `contracts/scheduling/README.md`, "Clock Sources"): `true`
    /// when the pair's latest dispatch did not serve the clock occurrence it answered: it never
    /// ran (it settled as interrupted) or its failure paused the pair of a task that is not
    /// sensitive. Absent (`false`), a clock reads `last_dispatched_unix_ms` as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clock_owed: bool,
}

impl TaskRuntimeSnapshot {
    /// #477 CK-2: when the pair's latest dispatch was admitted, as a clock reads it: a clock's
    /// occurrence at or before it is served. `None` when the pair has no dispatch, or when its
    /// latest one left its occurrence owed (`clock_owed`): every occurrence is then unserved, as
    /// for a pair never dispatched.
    pub fn clock_served_unix_ms(&self) -> Option<u64> {
        self.last_dispatched_unix_ms.filter(|_| !self.clock_owed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceSnapshot {
    pub instance_id: String,
    pub server_id: String,
    pub game_id: String,
    pub host_id: String,
    pub available: bool,
    pub capability_operation_ids: Vec<String>,
    pub preferred_task_ids: Vec<String>,
}

/// Who published a manual priority offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorityOffsetOrigin {
    User,
    Agent,
}

/// One manual priority offset in milli. An entry naming an instance overrides the task-level
/// entry for that instance; a candidate without either gets no offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriorityOffset {
    pub task_id: String,
    #[serde(default)]
    pub instance_id: Option<String>,
    pub offset_milli: i32,
    pub origin: PriorityOffsetOrigin,
    pub observed_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationFacts {
    pub ledger_position: u64,
    pub fact_snapshot_id: String,
    pub facts: Vec<ObservedFact>,
    pub outcomes: Vec<ObservedOutcome>,
    pub tasks: Vec<TaskRuntimeSnapshot>,
    pub instances: Vec<InstanceSnapshot>,
    /// Manual priority offsets; absent in older planning documents and fixtures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub priority_offsets: Vec<PriorityOffset>,
}

/// Workflow #428 S168-LB1a (since 0.12.55; `contracts/instance-fact-store.md`, "Left out of the
/// projection"): the instance facts the Runtime's projection left out of an evaluation's input for
/// their record list's rows, more than [`MAX_OBSERVED_RECORD_LIST_ROWS`]: per instance alias, the
/// keys left out for it (an instance record's own instance; every instance of a server or game
/// record's server or game). A predicate or a document that reads such a key reads it as missing
/// (`fact_missing`), and the key raises no fact refresh demand on that instance: a reading cannot
/// shorten a list, so a refresh would be asked for at every evaluation and never served. Memory
/// only: none of it enters a snapshot or decision identity.
///
/// Workflow #455 G-R2s round 2 (register §1.369; `contracts/resource-targets.md`, "A game whose
/// root cannot be composed"): also the instances whose resource target record the Runtime
/// leaves out whole, because the scheduler workbench cannot compose their game's root
/// ([`LeftOutFacts::void_targets`]): every candidate of such an instance is computed as on an
/// instance without a target record, with the reason
/// `resource_target_root_uncomposed`. Fix round 3: the void is part of the decision identity
/// (`targets_void_decision_id`) of such a candidate on an instance that holds a target record
/// (fix round 4: only there, where it changes the decision); it enters no snapshot.
///
/// #455 P2 (register §1.505; `contracts/scheduling/README.md`, "A pool read from rows of a
/// list"): also the readings the host computed for the pools read from rows of a list
/// ([`LeftOutFacts::give_pool_readings`]), whose lists the projection leaves out; each list's key
/// is left out for its pool's instance with them.
///
/// #477 LF-1 (register §1.509): also the pairs whose latest scheduled dispatch carried a
/// `run_cap`, with when that run ended ([`LeftOutFacts::give_handed_runs`], [`HandedRuns`]); #455
/// RR3c (register §1.543) and RR3d (register §1.548): and every dispatch that carried
/// `gaps_remaining`, with what it was told.
///
/// Workflow #455 RR3 (register §1.538; `contracts/resource-targets.md`, "Needs computed from the
/// records"): also what the host computed, for each instance that holds stored records, of what
/// the recorded characters still need ([`LeftOutFacts::give_record_needs`], [`RecordNeeds`]). The
/// evaluator stacks it on the instance's stored goals and hashes its identity into the decision
/// identity of every candidate of the instance; it enters no snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeftOutFacts {
    keys: BTreeMap<String, BTreeSet<String>>,
    /// G-R2s round 2: the instances whose target record is left out whole, by alias.
    void_targets: BTreeSet<String>,
    /// #455 P2: the readings given to the pools read from rows of a list, by pool id.
    pool_readings: GivenPoolReadings,
    /// #477 LF-1: the pairs whose latest scheduled dispatch carried a `run_cap`; #455 RR3d: and
    /// every dispatch that carried `gaps_remaining`.
    handed_runs: HandedRuns,
    /// Workflow #455 RR3: the needs computed from each instance's stored records.
    record_needs: RecordNeeds,
}

/// #477 LF-1 (register §1.509; `contracts/scheduling/README.md`, "Pool lines"): the pairs whose
/// latest scheduled dispatch carried a `run_cap` on its `policy_dispatch_parameters`, by instance
/// alias and then task id, each with the time that run ended, `None` while it has not. A pool
/// such a run's task consumes is not believed until it is read after that run's end: while one
/// of them has not ended, or ended after the pool's reading was observed, the pool's reading is
/// unknown (`fact_stale`) for every reader of the evaluation ([`PoolValues`]). The host notes them
/// from the dispatches' recorded reasons ([`HandedRuns::note_dispatch`]) and gives them beside the
/// left-out facts. Memory only: none of it enters a snapshot or decision identity.
///
/// #455 RR3c (register §1.543; `contracts/scheduling/README.md`, "Pool lines"): also the
/// dispatches whose recorded `policy_dispatch_parameters` carried `gaps_remaining`, each with the
/// turns it was told (its `run_cap`, 1 without one) and the gaps it was handed. A pool the
/// production told under its gap has reached that gap is not believed either until it is read
/// after those runs' end: for every reader of the evaluation, a resource target's observation of
/// its pool and the holdings of the needs computed from the records ([`produced_unread`], the one
/// judgement they read).
///
/// #455 RR3d (register §1.548; `contracts/scheduling/README.md`, "Pool lines"): the host notes
/// every admitted dispatch it holds at the inputs' ledger position, in the order of their
/// admission, but one whose run failed at its entry, which consumed and produced nothing. Each
/// pair's latest noted dispatch decides the pools its task consumes (LF-1, unchanged), and every
/// noted dispatch that carried `gaps_remaining` is kept beside it, so a later dispatch of the pair
/// no longer erases what an earlier one was told: the production told under a pool's gap adds up
/// since the pool's reading ([`HandedRuns::produced_unshown`]). Bounded by what the host's journal
/// keeps of a pair (its latest admitted dispatches); an older one is not counted.
///
/// Workflow #522 BOOK-B4b-3 (`contracts/scheduling/README.md`, "Pool lines", *A run its row covers*):
/// a run the resource book row of the pool's key already holds is passed over by both rules
/// ([`covered`]), when the host noted which run it was and when it was dispatched
/// ([`HandedRuns::note_dispatch_at`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandedRuns {
    /// #477 LF-1: by instance alias and then task id, the pairs whose latest noted dispatch carried
    /// a `run_cap`, each with that run.
    capped: BTreeMap<String, BTreeMap<String, NotedRun>>,
    /// #455 RR3c and RR3d: every noted dispatch that carried `gaps_remaining` with a gap of at
    /// least 1, in the order noted (their admission's).
    told: Vec<ToldRun>,
    /// #455 RR3e (register §1.560): by instance alias and then task id, the place of each pair's
    /// latest noted dispatch in the order noted (the first noted is 1), which the owed reading of
    /// a list compares with the place of the dispatches that leave a pool unread.
    latest: BTreeMap<String, BTreeMap<String, u64>>,
    /// #455 RR3e: how many dispatches were noted.
    noted: u64,
}

/// #455 RR3c and RR3d: one noted dispatch that carried `gaps_remaining`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ToldRun {
    /// #455 RR3e (register §1.560): its place in the order noted.
    place: u64,
    /// Its task's id, as the pair's task snapshot is keyed.
    task_id: String,
    /// Workflow #522 BOOK-B4b-3: its instance, by alias.
    instance_id: String,
    /// Its run, with when it was dispatched and ended.
    run: NotedRun,
    /// The turns it was told: its `run_cap`, 1 without one.
    turns: u64,
    /// Its `gaps_remaining` records of a gap of at least 1, `(effect_index, gap)`.
    gaps: Vec<(usize, u64)>,
}

impl ToldRun {
    /// #455 RR3c ruling 1 (register §1.543): the gap this dispatch was told on `pool_id`, for one
    /// of its records `{effect_index: j, gap_remaining: g}` whose entry `j` of the `produces` of
    /// `task`, as the catalogue in force declares it, is on the pool; the least of them where
    /// several are. `None` when it was told none there: an entry the task no longer has is passed
    /// over.
    fn gap_on(&self, task: &TaskSpec, pool_id: &str) -> Option<u64> {
        self.gaps
            .iter()
            .filter_map(|&(index, gap)| {
                task.produces
                    .get(index)
                    .is_some_and(|effect| effect.pool_id == pool_id)
                    .then_some(gap)
            })
            .min()
    }
}

impl HandedRuns {
    /// Notes a scheduled dispatch of `task_id` on `instance_id`, whose run ended at
    /// `ended_at_unix_ms` (`None` while it runs), from its recorded `reasons`. #455 RR3d (register
    /// §1.548): the host notes the dispatches in the order of their admission, so each one noted is
    /// its pair's latest so far. #477 LF-1: one that carries a `run_cap` on
    /// `policy_dispatch_parameters` becomes the pair's capped run; any other takes its place, so
    /// the pair has none (a later dispatch handed no `run_cap` takes the place of the one that
    /// was). #455 RR3c: one that carries `gaps_remaining` there with a gap of at least 1 is kept
    /// too, with the turns it was told (its `run_cap`, 1 without one) and those gaps, after every
    /// such dispatch noted before it, of its pair or another. Workflow #522 BOOK-B4b-3: it says
    /// nothing of which run it was and when it was dispatched, so no resource book covers it
    /// ([`Self::note_dispatch_at`]).
    pub fn note_dispatch<'r>(
        &mut self,
        task_id: &str,
        instance_id: &str,
        ended_at_unix_ms: Option<u64>,
        reasons: impl IntoIterator<Item = &'r Outcome>,
    ) {
        let run = NotedRun {
            dispatched: None,
            ended_at_unix_ms,
        };
        self.note(task_id, instance_id, run, reasons);
    }

    /// Workflow #522 BOOK-B4b-3: [`Self::note_dispatch`] of the dispatch of the run `run_id`, admitted
    /// at `dispatched_at_unix_ms`, the time its pair's task snapshot names as `last_dispatched_unix_ms`
    /// while it is the latest: once its run ended, the row of a key the host marked so covers it
    /// ([`covered`]). `run_id` is the run identifier's text, as the row names the run that last set it
    /// ([`GivenBooks::give_covering`]). Without such a row it is noted as by [`Self::note_dispatch`].
    pub fn note_dispatch_at<'r>(
        &mut self,
        task_id: &str,
        instance_id: &str,
        run_id: &str,
        dispatched_at_unix_ms: u64,
        ended_at_unix_ms: Option<u64>,
        reasons: impl IntoIterator<Item = &'r Outcome>,
    ) {
        let run = NotedRun {
            dispatched: Some((dispatched_at_unix_ms, run_id.to_owned())),
            ended_at_unix_ms,
        };
        self.note(task_id, instance_id, run, reasons);
    }

    fn note<'r>(
        &mut self,
        task_id: &str,
        instance_id: &str,
        run: NotedRun,
        reasons: impl IntoIterator<Item = &'r Outcome>,
    ) {
        // #455 RR3e (register §1.560): its place in the order noted, the pair's latest.
        self.noted = self.noted.saturating_add(1);
        let place = self.noted;
        self.latest
            .entry(instance_id.to_owned())
            .or_default()
            .insert(task_id.to_owned(), place);
        let mut run_cap = None;
        let mut gaps = Vec::new();
        for reason in reasons {
            if !reason.is(PolicyCode::PolicyDispatchParameters) {
                continue;
            }
            run_cap =
                run_cap.or_else(|| reason.value("run_cap").map(|cap| cap.as_u64().unwrap_or(1)));
            gaps.extend(
                reason
                    .value("gaps_remaining")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|record| {
                        let index = usize::try_from(record.get("effect_index")?.as_u64()?).ok()?;
                        let gap = record.get("gap_remaining")?.as_u64()?;
                        (gap >= 1).then_some((index, gap))
                    }),
            );
        }
        if run_cap.is_some() {
            self.capped
                .entry(instance_id.to_owned())
                .or_default()
                .insert(task_id.to_owned(), run.clone());
        } else if let Some(pairs) = self.capped.get_mut(instance_id) {
            pairs.remove(task_id);
            if pairs.is_empty() {
                self.capped.remove(instance_id);
            }
        }
        if !gaps.is_empty() {
            self.told.push(ToldRun {
                place,
                task_id: task_id.to_owned(),
                instance_id: instance_id.to_owned(),
                run,
                turns: run_cap.unwrap_or(1),
                gaps,
            });
        }
    }

    /// #477 LF-1: whether a reading of `pool_id` observed at `observed_at_unix_ms` misses a pair's
    /// latest noted run that carried a `run_cap` (one that has not ended, or ended after the
    /// reading), of a task of `tasks` that consumes the pool. Workflow #522 BOOK-B4b-3: but one the
    /// row of the pool's key covers (`covering`).
    fn consumed_unshown(
        &self,
        tasks: &[TaskSpec],
        pool_id: &str,
        observed_at_unix_ms: u64,
        covering: Option<&CoveringRow<'_>>,
    ) -> bool {
        self.capped.iter().any(|(instance_id, pairs)| {
            pairs.iter().any(|(task_id, run)| {
                run.after(observed_at_unix_ms)
                    && tasks.iter().any(|task| {
                        task.id == *task_id
                            && task.consumes.iter().any(|effect| effect.pool_id == pool_id)
                    })
                    && !covering.is_some_and(|row| row.covers(task_id, instance_id, run))
            })
        })
    }

    /// #455 RR3c ruling 1 and RR3d ruling 2 (register §1.543, §1.548): whether a reading of
    /// `pool_id` observed at `observed_at_unix_ms` misses the production told under the pool's gap
    /// since it. Of the noted dispatches whose run has not ended or ended after the reading, of a
    /// task of `tasks` (the catalogue in force) that produces the pool, and that were told a gap on
    /// it ([`ToldRun::gap_on`]), in the order noted (their admission's): whether for one of them
    /// the sum over it and those before it of `n·y` reaches the gap it was told times 1000, `n`
    /// each one's turns and `y` its task's production of the pool per run in thousandths, read as
    /// the goal term of `run_cap` reads it ([`crate::resource_targets::production_milli`]; a task
    /// that yields nothing per run, its amount pending, is passed over). Checked: an overflow
    /// counts as reached. With one such dispatch this is RR3c's `n·y ≥ g·1000`. Workflow #522
    /// BOOK-B4b-3: what a run the row of the pool's key covers (`covering`) was told is no part of the
    /// sum: the row holds what it gave.
    fn produced_unshown(
        &self,
        tasks: &[TaskSpec],
        pool_id: &str,
        observed_at_unix_ms: u64,
        covering: Option<&CoveringRow<'_>>,
    ) -> bool {
        if self.told.is_empty() {
            return false;
        }
        let producers = tasks
            .iter()
            .filter_map(|task| {
                let produced = crate::resource_targets::production_milli(&task.produces, pool_id);
                (produced > 0).then_some((task.id.as_str(), (task, produced)))
            })
            .collect::<BTreeMap<_, _>>();
        let mut sum = Some(0_u128);
        self.told.iter().any(|run| {
            if !run.run.after(observed_at_unix_ms)
                || covering.is_some_and(|row| row.covers(&run.task_id, &run.instance_id, &run.run))
            {
                return false;
            }
            let Some(&(task, produced)) = producers.get(run.task_id.as_str()) else {
                return false;
            };
            let Some(gap) = run.gap_on(task, pool_id) else {
                return false;
            };
            sum = sum.and_then(|total| {
                u128::from(run.turns)
                    .checked_mul(produced)
                    .and_then(|part| total.checked_add(part))
            });
            sum.is_none_or(|total| total >= u128::from(gap) * 1_000)
        })
    }

    /// #455 RR3e ruling 3 (register §1.560): the place in the order noted of the latest noted
    /// dispatch of the pair (`task_id`, `instance_id`); `None` when none of it was noted.
    fn latest_noted(&self, task_id: &str, instance_id: &str) -> Option<u64> {
        self.latest
            .get(instance_id)
            .and_then(|pairs| pairs.get(task_id))
            .copied()
    }

    /// #455 RR3e ruling 3 (register §1.560): the place in the order noted of the latest of the
    /// dispatches that leave a reading of `pool_id` observed at `observed_at_unix_ms` unread, of the
    /// tasks of `tasks`: each pair LF-1 reads for it ([`Self::consumed_unshown`]: its latest
    /// dispatch carried a `run_cap`, its task consumes the pool, its run has not ended or ended
    /// after the reading), and, once the production told under the pool's gap reaches the gap
    /// ([`Self::produced_unshown`]), every dispatch that sum counts. `None` when none leaves it
    /// unread. An unread episode of the pool is what these dispatches leave: it lasts until a
    /// reading observed at or after their end, and a dispatch admitted after the latest of them is
    /// after the episode began. It is asked of a pool read from rows of a list alone, which no
    /// resource book covers a run of.
    fn unread_since(
        &self,
        tasks: &[TaskSpec],
        pool_id: &str,
        observed_at_unix_ms: u64,
    ) -> Option<u64> {
        let mut since = None::<u64>;
        for (instance_id, pairs) in &self.capped {
            for (task_id, run) in pairs {
                let consumes = tasks.iter().any(|task| {
                    task.id == *task_id
                        && task.consumes.iter().any(|effect| effect.pool_id == pool_id)
                });
                if consumes && run.after(observed_at_unix_ms) {
                    since = since.max(self.latest_noted(task_id, instance_id));
                }
            }
        }
        if self.produced_unshown(tasks, pool_id, observed_at_unix_ms, None) {
            for run in &self.told {
                let counted = run.run.after(observed_at_unix_ms)
                    && tasks.iter().any(|task| {
                        task.id == run.task_id
                            && crate::resource_targets::production_milli(&task.produces, pool_id)
                                > 0
                            && run.gap_on(task, pool_id).is_some()
                    });
                if counted {
                    since = since.max(Some(run.place));
                }
            }
        }
        since
    }
}

impl LeftOutFacts {
    /// #477 LF-1 (register §1.509): gives the evaluation the pairs whose latest scheduled dispatch
    /// carried a `run_cap` (#455 RR3c, register §1.543, and RR3d, register §1.548: and every
    /// dispatch that carried `gaps_remaining`).
    pub fn give_handed_runs(&mut self, runs: HandedRuns) {
        self.handed_runs = runs;
    }

    /// #455 P2 (register §1.505, rulings 6 and 8): gives the evaluation the readings the host
    /// computed for the pools read from rows of a list. Each reading's list key is noted as left
    /// out for its pool's instance, so a pool whose reading is unknown raises no fact refresh
    /// demand: the refresh asks the instance's recognition maintenance package, whose marks never
    /// name a list's key, and the package that reads the list is scheduled by its own rule.
    /// Workflow #522 BOOK-B4a-2: a key of the resource books given with them is left out of
    /// nothing: its reading is asked for as any key's is.
    pub fn give_pool_readings(&mut self, readings: GivenPoolReadings) {
        for reading in readings.readings.values() {
            self.insert(&reading.instance_id, &reading.fact_key);
        }
        self.pool_readings = readings;
    }

    /// #455 P2: the readings given to the pools read from rows of a list.
    pub fn pool_readings(&self) -> &GivenPoolReadings {
        &self.pool_readings
    }

    /// Workflow #455 RR3 (register §1.538, ruling 6): gives the evaluation the needs the host
    /// computed from each instance's stored records, for this evaluation alone.
    pub fn give_record_needs(&mut self, needs: RecordNeeds) {
        self.record_needs = needs;
    }

    /// Workflow #455 RR3: the needs computed from each instance's stored records.
    pub fn record_needs(&self) -> &RecordNeeds {
        &self.record_needs
    }

    /// Workflow #455 G-R2s round 2: leaves out the resource target record of the instance
    /// `instance_id` for every candidate of it, as long as its game's root cannot be composed.
    pub fn void_targets(&mut self, instance_id: &str) {
        self.void_targets.insert(instance_id.to_owned());
    }

    /// Whether the resource target record of the instance `instance_id` is left out whole.
    pub fn targets_void(&self, instance_id: &str) -> bool {
        self.void_targets.contains(instance_id)
    }

    /// Notes `fact_key` as left out for the instance `instance_id`.
    pub fn insert(&mut self, instance_id: &str, fact_key: &str) {
        self.keys
            .entry(instance_id.to_owned())
            .or_default()
            .insert(fact_key.to_owned());
    }

    /// Whether `fact_key` was left out for the instance `instance_id`.
    pub fn covers(&self, instance_id: &str, fact_key: &str) -> bool {
        self.keys
            .get(instance_id)
            .is_some_and(|keys| keys.contains(fact_key))
    }

    /// Whether nothing was left out.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.void_targets.is_empty()
    }
}

/// #455 P2 (register §1.505; `contracts/scheduling/README.md`, "A pool read from rows of a list"):
/// what the host computed, before one evaluation, for each pool whose observation is `list_rows`,
/// by pool id. The evaluator is given these readings and reads no list: the number goes where a
/// fact pool's projected reading goes ([`project_fact_pools_with_readings`]), and every reader of
/// a pool's reading takes the reading's freshness, or its reason, from here. Memory only: none of
/// it enters a snapshot or decision identity beyond that number.
///
/// Workflow #522 BOOK-B4a-2: also what the host gives of its instances' resource books
/// ([`GivenBooks`]), which every reader of a key that holds a row reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GivenPoolReadings {
    readings: BTreeMap<String, GivenPoolReading>,
    /// #455 RR3e ruling 2 (register §1.560; `contracts/scheduling/README.md`, "A pool read from
    /// rows of a list", "The list's reader"): by instance alias and then list key, the catalog task
    /// whose scheduled run published the list record the readings were computed from, as the host
    /// noted it in memory when that run published it; none for a list another run published.
    readers: BTreeMap<String, BTreeMap<String, String>>,
    /// Workflow #522 BOOK-B4a-2: the resource books of the instances whose books are in use.
    books: GivenBooks,
}

/// #455 P2: the reading the host computed for one pool read from rows of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenPoolReading {
    /// The instance of the pool's scope, by alias.
    pub instance_id: String,
    /// The list's key, under `inventory.list.`.
    pub fact_key: String,
    pub state: GivenReadingState,
}

/// #455 P2: a pool's reading computed from a list's rows, or why there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenReadingState {
    /// The sum of the declared rows, from the list observed at `observed_at_unix_ms`, fresh until
    /// the list's own expiry.
    Read {
        value: u64,
        observed_at_unix_ms: u64,
        expires_at_unix_ms: Option<u64>,
    },
    /// No number, and why.
    Unknown(ListRowsUnknown),
}

/// #455 P2 (register §1.505, ruling 3): why a pool read from rows of a list has no reading, each
/// the reason a fact reading has for it (a list past its expiry is the evaluation's to judge, by
/// the expiry given with the reading: `fact_expired`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRowsUnknown {
    /// The instance holds no list under the key, or a timeline reset invalidated it:
    /// `fact_missing`.
    FactMissing,
    /// The list's confidence is below the pool's `ledger_fact` minimum: `fact_low_confidence`.
    FactLowConfidence,
    /// A named row's value is no non-negative integer, the sum exceeds 2^53 − 1, or (fix round 1)
    /// the list is not keyed as the pool declares it (a row without a text under its key column,
    /// or no row with its value column): `type_mismatch`.
    TypeMismatch,
}

impl ListRowsUnknown {
    /// The fact reading's reason it is.
    pub(crate) const fn reason(self) -> UnknownReason {
        match self {
            Self::FactMissing => UnknownReason::FactMissing,
            Self::FactLowConfidence => UnknownReason::FactLowConfidence,
            Self::TypeMismatch => UnknownReason::TypeMismatch,
        }
    }
}

/// #455 P2: a reading the host gave, read: its value, its observation time and its expiry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GivenRead {
    pub(crate) value: u64,
    pub(crate) observed_at_unix_ms: u64,
    pub(crate) expires_at_unix_ms: Option<u64>,
}

impl GivenPoolReadings {
    /// Gives the pool `pool_id` its reading; a later one for the same pool replaces it.
    pub fn give(&mut self, pool_id: impl Into<String>, reading: GivenPoolReading) {
        self.readings.insert(pool_id.into(), reading);
    }

    /// The reading given to the pool `pool_id`.
    pub fn get(&self, pool_id: &str) -> Option<&GivenPoolReading> {
        self.readings.get(pool_id)
    }

    /// Whether no pool was given a reading and no instance's resource book is in use.
    pub fn is_empty(&self) -> bool {
        self.readings.is_empty() && self.books.is_empty()
    }

    /// Workflow #522 BOOK-B4a-2: gives the resource books in use, replacing those given before.
    pub fn give_books(&mut self, books: GivenBooks) {
        self.books = books;
    }

    /// Workflow #522 BOOK-B4a-2: the resource books in use.
    pub fn books(&self) -> &GivenBooks {
        &self.books
    }

    /// #455 RR3e ruling 2 (register §1.560): binds each list the readings were computed from (by
    /// its instance and key) to the catalog task `reader_of` names for it, the task whose scheduled
    /// run published its record; a list it names none for has no reader.
    pub fn bind_readers(&mut self, mut reader_of: impl FnMut(&str, &str) -> Option<String>) {
        let lists = self
            .readings
            .values()
            .map(|reading| (reading.instance_id.clone(), reading.fact_key.clone()))
            .collect::<BTreeSet<_>>();
        for (instance_id, fact_key) in lists {
            if let Some(task_id) = reader_of(&instance_id, &fact_key) {
                self.readers
                    .entry(instance_id)
                    .or_default()
                    .insert(fact_key, task_id);
            }
        }
    }

    /// #455 RR3e ruling 2: the catalog task bound to the list `fact_key` of the instance
    /// `instance_id` ([`Self::bind_readers`]).
    pub fn reader(&self, instance_id: &str, fact_key: &str) -> Option<&str> {
        self.readers
            .get(instance_id)
            .and_then(|lists| lists.get(fact_key))
            .map(String::as_str)
    }

    /// #455 RR3e ruling 2: whether any list is bound to a reader.
    pub(crate) fn has_readers(&self) -> bool {
        !self.readers.is_empty()
    }

    /// #455 P2 fix round 1: each pool read from rows of the list `fact_key` of the instance
    /// `instance_id` that the host computed a number for, with that reading, in the order of the
    /// pools' ids.
    pub(crate) fn list_reads<'s>(
        &'s self,
        instance_id: &'s str,
        fact_key: &'s str,
    ) -> impl Iterator<Item = (&'s str, GivenRead)> + 's {
        self.readings.iter().filter_map(move |(pool_id, reading)| {
            if reading.instance_id != instance_id || reading.fact_key != fact_key {
                return None;
            }
            match reading.state {
                GivenReadingState::Read {
                    value,
                    observed_at_unix_ms,
                    expires_at_unix_ms,
                } => Some((
                    pool_id.as_str(),
                    GivenRead {
                        value,
                        observed_at_unix_ms,
                        expires_at_unix_ms,
                    },
                )),
                GivenReadingState::Unknown(_) => None,
            }
        })
    }

    /// `pool`'s reading when the host computed a number for it.
    pub(crate) fn read(&self, pool: &PoolSpec) -> Option<GivenRead> {
        match self.readings.get(&pool.id)?.state {
            GivenReadingState::Read {
                value,
                observed_at_unix_ms,
                expires_at_unix_ms,
            } => Some(GivenRead {
                value,
                observed_at_unix_ms,
                expires_at_unix_ms,
            }),
            GivenReadingState::Unknown(_) => None,
        }
    }

    /// Why the `ledger_fact` pool `pool`, read from rows of a list, has no value at `time`, in the
    /// order [`live_pool_unknown_reason`] gives a fact pool's: no reading given (`fact_missing`),
    /// the reason the host gave, a list past its expiry (`fact_expired`), or a number above a
    /// constant capacity (`type_mismatch`). `None` for a usable reading, and for a pool of another
    /// value source.
    pub(crate) fn unknown_reason(
        &self,
        pool: &PoolSpec,
        time: EvaluationTime,
    ) -> Option<UnknownReason> {
        if pool.value_source.is_static() {
            return None;
        }
        let Some(reading) = self.readings.get(&pool.id) else {
            return Some(UnknownReason::FactMissing);
        };
        let (value, expires_at_unix_ms) = match reading.state {
            GivenReadingState::Unknown(unknown) => return Some(unknown.reason()),
            GivenReadingState::Read {
                value,
                expires_at_unix_ms,
                ..
            } => (value, expires_at_unix_ms),
        };
        if expires_at_unix_ms.is_some_and(|expiry| time.unix_ms > expiry) {
            Some(UnknownReason::FactExpired)
        } else if !usable_pool_value(pool, value) {
            Some(UnknownReason::TypeMismatch)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolValueSnapshot {
    pub pool_id: String,
    pub value: u64,
    pub observed_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostResourceSnapshot {
    pub host_id: String,
    pub cpu_available_milli: u16,
    pub gpu_available_milli: u16,
    pub io_available_milli: u16,
    #[serde(default = "default_host_responsiveness_basis_points")]
    pub host_responsiveness_basis_points: u16,
    #[serde(default)]
    pub third_party_pressure_basis_points: u16,
    #[serde(default = "default_heavy_dispatch_limit")]
    pub heavy_dispatch_limit: u16,
    #[serde(default)]
    pub active_heavy_dispatches: u16,
    /// Workflow #385 PM-CFG: `performance.load.heavy_threshold_milli` in effect. A weighted
    /// load whose `cpu_milli + gpu_milli + io_milli` reaches it is heavy. The host's performance
    /// controller sets it with the heavy-dispatch budget (`apply_to_resources`), so the
    /// controller and the evaluator judge heavy work by one value. It is no member of the
    /// document: no configuration file or request names it.
    #[serde(skip, default = "default_heavy_threshold_milli")]
    pub heavy_threshold_milli: u64,
}

/// Workflow #385 PM-CFG: the default of `performance.load.heavy_threshold_milli` (PERF §10.1),
/// which a snapshot carries until the host's performance controller sets the value in effect.
pub const DEFAULT_HEAVY_THRESHOLD_MILLI: u64 = 1_500;

const fn default_host_responsiveness_basis_points() -> u16 {
    10_000
}

const fn default_heavy_dispatch_limit() -> u16 {
    1
}

const fn default_heavy_threshold_milli() -> u64 {
    DEFAULT_HEAVY_THRESHOLD_MILLI
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationResources {
    pub pools: Vec<PoolValueSnapshot>,
    pub hosts: Vec<HostResourceSnapshot>,
}

/// Workflow #427-B (`contracts/scheduling/README.md`, "Shared run limits"): the policy dispatches
/// that take a shared run limit's slots as the round starts, and the optional limit on how many
/// may be admitted or running at once. The Runtime reads them from its dispatch journal when it
/// evaluates a cycle ([`evaluate_with_run_slots`]); every other entry point has none: no
/// dispatch admitted beyond a host's `active_heavy_dispatches`, and no such limit. Memory only:
/// none of it enters a snapshot or a decision identity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunSlots {
    /// The load profile of each policy dispatch admitted and not yet settled (running, or
    /// admitted and not started), across every instance: one entry per dispatch. A refused
    /// dispatch was never admitted and a settled one is no longer, so neither has an entry.
    pub admitted_load_profiles: Vec<LoadProfile>,
    /// `performance.pacing.max_concurrent_runs`: at most this many policy dispatches admitted or
    /// running at once across every instance, those chosen earlier in the round included; at
    /// least 1. `None`: no such limit.
    pub max_concurrent_runs: Option<u16>,
}

/// UPD-1 fix round 3 (`contracts/scheduling-blackout.md`, "Order of the deferrals", position 4a):
/// the instances a Runtime gate holds whole, but for some exempt tasks, whatever the ranking. The
/// eligibility callback answers the gate for each candidate it is asked about; the round settles
/// some candidates before it asks (one behind its instance's selected candidate, one behind the
/// shared run limits, one a chain handover holds), and such a candidate of a held instance waits
/// here with the hold's reason and no wake, a fact refresh naming the hold's gate. So no candidate
/// of a held instance but an exempt task is ever left eligible and unselected. The Runtime passes
/// them when it evaluates a cycle ([`evaluate_with_instance_holds`]); every other entry point has
/// none. Memory only: none of it enters a snapshot or a decision identity.
///
/// #486 ASLEEP-1 (register §1.497; `contracts/scheduling/README.md`, "An asleep instance"): beside
/// the holds, the instances the Runtime names asleep ([`InstanceHolds::mark_asleep`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstanceHolds {
    holds: BTreeMap<String, WholeInstanceHold>,
    /// #486 ASLEEP-1: the instances asleep, by alias.
    asleep: BTreeSet<String>,
}

/// One held instance of [`InstanceHolds`] (named apart from the fact refresh's [`InstanceHold`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct WholeInstanceHold {
    reason: DecisionReason,
    gate: Code,
    exempt_tasks: BTreeSet<String>,
}

impl InstanceHolds {
    /// Holds every candidate of `instance_id` but those of `exempt_tasks` with `reason` (no wake);
    /// a fact refresh's deferral names `gate`. A later hold of the same instance replaces it.
    pub fn hold(
        &mut self,
        instance_id: impl Into<String>,
        reason: DecisionReason,
        gate: Code,
        exempt_tasks: BTreeSet<String>,
    ) {
        self.holds.insert(
            instance_id.into(),
            WholeInstanceHold {
                reason,
                gate,
                exempt_tasks,
            },
        );
    }

    /// The hold of `task_id` on `instance_id`: none for an instance not held or an exempt task.
    fn held(&self, task_id: &str, instance_id: &str) -> Option<&WholeInstanceHold> {
        self.holds
            .get(instance_id)
            .filter(|hold| !hold.exempt_tasks.contains(task_id))
    }

    /// #486 ASLEEP-1 (register §1.497; `contracts/scheduling/README.md`, "An asleep instance"):
    /// names `instance_id` asleep: its emulator stands stopped by its idle action, and nothing but
    /// that stop withdrew its availability. While its snapshot holds it unavailable, an evaluation
    /// judges it as if it were available, through every gate an available instance's candidates
    /// go through, and selects nothing on it: the candidate the round would select there carries
    /// `instance_asleep_wake_due`, and no dispatch is made. #486 ASLEEP-5 (register §1.524): with
    /// no wake of its own (until 0.12.83 the evaluation's time).
    /// #486 ASLEEP-2 (register §1.506): so is an instance whose application its idle action closed
    /// or is closing, whose snapshot holds it available: it is judged as it is, and nothing is
    /// selected on it either.
    pub fn mark_asleep(&mut self, instance_id: impl Into<String>) {
        self.asleep.insert(instance_id.into());
    }

    /// #486 ASLEEP-1: the instances of `instances` named asleep, each whose snapshot holds it
    /// unavailable held available in `instances` (the evaluation's own projection of its input,
    /// never the input) so that the evaluation judges it as an available instance; every other
    /// snapshot is left as it is. #486 ASLEEP-2: a named instance whose snapshot holds it available
    /// is asleep as well, its snapshot unchanged.
    fn judge_asleep_as_available(&self, instances: &mut [InstanceSnapshot]) -> BTreeSet<String> {
        let mut judged = BTreeSet::new();
        for instance in instances {
            if self.asleep.contains(&instance.instance_id) {
                instance.available = true;
                judged.insert(instance.instance_id.clone());
            }
        }
        judged
    }
}

/// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One pick per device per round"): the
/// device each instance runs on, by alias. The members of one device group share one device key,
/// and a round selects at most one candidate per device: the device's first candidate in the
/// allocation order wins it, and every later candidate of another member waits with
/// `device_group_waiting` (`selected`, the winner's alias and task). An instance the map does not
/// name is a device of its own, as every instance was before MAPP-1. The Runtime derives the map
/// from its configuration at the start and passes it beside the instance holds
/// ([`evaluate_with_device_groups`]); memory only, never part of the facts, a snapshot or a
/// decision identity.
///
/// Workflow #437 ORD-1b (`contracts/scheduling/README.md`, "Order within one device"): with the
/// order inputs ([`DeviceGroups::with_order`]) a device of several selects among its members'
/// candidates by the order within one device instead; the map alone ([`DeviceGroups::new`])
/// selects as MAPP-1 does, so nothing changes until the Runtime passes the inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceGroups {
    devices: BTreeMap<String, String>,
    order: Option<DeviceOrder>,
}

impl DeviceGroups {
    /// The device key of each member, by its alias.
    pub fn new(devices: BTreeMap<String, String>) -> Self {
        Self {
            devices,
            order: None,
        }
    }

    /// Workflow #437 ORD-1b: the same map with the order inputs of its devices of several.
    pub fn with_order(mut self, order: DeviceOrder) -> Self {
        self.order = Some(order);
        self
    }

    /// The device key of `instance_id`: its own alias when the map names it not.
    fn device<'a>(&'a self, instance_id: &'a str) -> &'a str {
        self.devices
            .get(instance_id)
            .map_or(instance_id, String::as_str)
    }
}

/// Workflow #437 ORD-1b: the longest queue wait of a task that declares no `max_queue_wait_ms`,
/// until the Runtime passes the configured one ([`DeviceOrder::default_max_queue_wait_ms`]).
pub const DEFAULT_MAX_QUEUE_WAIT_MS: u64 = 1_800_000;

/// Workflow #437 ORD-1b (`contracts/scheduling/README.md`, "Order within one device"): what the
/// order within a device of several reads beside the device map: the member in front of each
/// device, when each waiting contender's wait began, and the longest wait of a task that declares
/// none. Empty, every device has none in front and every wait begins at the evaluation's time.
/// Memory only, never part of the facts, a snapshot or a decision identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceOrder {
    /// The aliases named in front of their devices; at most one per device.
    fronts: BTreeSet<String>,
    /// When the wait of each (task id, instance alias) began, in Unix milliseconds.
    wait_starts: BTreeMap<(String, String), u64>,
    /// The longest queue wait of a task that declares none.
    default_max_queue_wait_ms: u64,
}

impl Default for DeviceOrder {
    fn default() -> Self {
        Self {
            fronts: BTreeSet::new(),
            wait_starts: BTreeMap::new(),
            default_max_queue_wait_ms: DEFAULT_MAX_QUEUE_WAIT_MS,
        }
    }
}

impl DeviceOrder {
    /// Names the member `alias` the application in front of its device. Two members of one
    /// device named in front refuse the evaluation.
    pub fn front(mut self, alias: impl Into<String>) -> Self {
        self.fronts.insert(alias.into());
        self
    }

    /// The wait of `task_id`'s candidate on `alias` began at `unix_ms`. A contender without one
    /// waits from the evaluation's time.
    pub fn wait_start(
        mut self,
        task_id: impl Into<String>,
        alias: impl Into<String>,
        unix_ms: u64,
    ) -> Self {
        self.wait_starts
            .insert((task_id.into(), alias.into()), unix_ms);
        self
    }

    /// The longest queue wait of a task that declares none ([`DEFAULT_MAX_QUEUE_WAIT_MS`]
    /// without it).
    pub fn default_max_queue_wait_ms(mut self, limit_ms: u64) -> Self {
        self.default_max_queue_wait_ms = limit_ms;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationTime {
    pub unix_ms: u64,
    pub monotonic_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EligibilityState {
    True,
    False,
    Unknown,
}

/// Explicit instance identity for a pure catalog query, without runtime facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineQueryContext {
    pub instance_id: String,
    pub server_id: String,
    pub game_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineAvailability {
    pub state: EligibilityState,
    /// Half-open Unix-millisecond interval containing the query time, if active.
    pub active_interval: Option<(u64, u64)>,
    pub next_wake_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineEventInspection {
    pub event_id: String,
    pub scope: ScopeSelector,
    pub scope_applies: bool,
    pub availability: TimelineAvailability,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineInspection {
    pub catalog_id: String,
    pub catalog_version: u64,
    pub catalog_hash: String,
    pub time: EvaluationTime,
    pub context: TimelineQueryContext,
    pub events: Vec<TimelineEventInspection>,
    pub next_wake_unix_ms: Option<u64>,
}

/// Inspects selected events using the same availability owner as TimelineActive.
/// No clocks, facts, resources, capabilities or task state are read or synthesized.
pub fn inspect_timeline(
    catalog: &CompiledCatalog,
    time: EvaluationTime,
    context: &TimelineQueryContext,
    event_ids: &[String],
) -> PolicyEvaluationResult<TimelineInspection> {
    validate_instance_alias(&context.instance_id)?;
    validate_id("server id", &context.server_id)?;
    validate_id("game id", &context.game_id)?;
    validate_count("event ids", event_ids.len(), crate::MAX_TIMELINE_EVENTS)?;
    if event_ids.is_empty() {
        return Err(PolicyEvaluationError::invalid(
            "at least one event id is required",
        ));
    }
    validate_unique_ids("event id", event_ids)?;
    let selected = catalog
        .catalog()
        .timeline
        .events
        .iter()
        .map(|event| (event.id.as_str(), event))
        .collect::<BTreeMap<_, _>>();
    let mut events = Vec::with_capacity(event_ids.len());
    let mut next_wake = None;
    for id in event_ids {
        let event = selected.get(id.as_str()).ok_or_else(|| {
            PolicyEvaluationError::invalid(format!("unknown timeline event '{id}'"))
        })?;
        let scope_applies = scope_matches_identity(
            &event.scope,
            &context.instance_id,
            &context.server_id,
            &context.game_id,
        );
        let availability = timeline_availability(event, time, scope_applies)?;
        next_wake = min_wake(next_wake, availability.next_wake_unix_ms);
        events.push(TimelineEventInspection {
            event_id: id.clone(),
            scope: event.scope.clone(),
            scope_applies,
            availability,
        });
    }
    Ok(TimelineInspection {
        catalog_id: catalog.summary().catalog_id.clone(),
        catalog_version: catalog.summary().catalog_version,
        catalog_hash: catalog.catalog_hash().to_owned(),
        time,
        context: context.clone(),
        events,
        next_wake_unix_ms: next_wake,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulingDecisionState {
    Eligible,
    Deferred,
    Blocked,
    Selected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectionSuggestion {
    pub scope: ScopeSelector,
    pub fact_key: String,
    pub reason: String,
}

/// One reason of a scheduling decision: a registered code with its values (Workflow #378
/// A2-P), which a selected chain persists as its `PolicyReasonRecord`, and developer text that
/// is never persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionReason {
    pub outcome: Outcome,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRank {
    pub priority: i16,
    pub aging_ms: u64,
    pub strategic_weight_milli: u32,
    pub urgency_milli: u16,
    pub load_cost_milli: u16,
    pub contention_penalty: i64,
    pub total_score: i64,
    /// The score stage's effective value (score + utility + offset, plus an applied resource
    /// target (RT-S1b)); 0 when no score applies.
    #[serde(default)]
    pub effective_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDecision {
    pub task_id: String,
    pub instance_id: Option<String>,
    pub eligibility: EligibilityState,
    pub state: SchedulingDecisionState,
    pub rank: Option<TaskRank>,
    pub detection_suggestions: Vec<DetectionSuggestion>,
    pub reasons: Vec<DecisionReason>,
    /// Workflow #386 SR-6b, MCP-19a (register §1.143 M19A-1): this decision's own wake, one of
    /// the values the evaluation's `next_wake_unix_ms` is the least of. Never serialized, so an
    /// evaluation's bytes are unchanged; a decision read back has none.
    #[serde(skip)]
    pub next_wake_unix_ms: Option<u64>,
    /// Idle plan first slice (0.12.181, the coordinator's ruling of 12-20;
    /// `contracts/runtime-config.md`, "What wakes an idle instance"): the end of the task's dispatch
    /// cooldown, set only on a decision deferred because that cooldown has not elapsed
    /// (`task_cooldown_active`), whose `next_wake_unix_ms` is the earlier of it and its trigger's
    /// next time. Only the host's idle plan reads it; never serialized, so an evaluation's bytes
    /// are unchanged and a decision read back has none.
    #[serde(skip)]
    pub cooldown_until_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchIntent {
    pub decision_id: String,
    pub task_id: String,
    pub instance_id: String,
    pub operation_id: String,
    pub procedure_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub procedure_binding_digest: Option<String>,
    pub catalog_hash: String,
    pub catalog_version: u64,
    pub input_ledger_position: u64,
    pub fact_snapshot_id: String,
    pub approval_refs: Vec<String>,
    pub reason_chain_id: String,
    pub expected_duration_ms: u64,
    #[serde(default)]
    pub yield_points: Vec<String>,
    pub load_profile: LoadProfile,
    pub prerequisites: DispatchPrerequisites,
}

/// Bounded look-ahead metadata for warming the next task package without granting execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreloadHint {
    pub task_id: String,
    pub package_ref: String,
    pub confidence_milli: u16,
    pub not_before_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchPrerequisites {
    pub fencing_required: bool,
    pub evaluated_at_unix_ms: u64,
    pub facts_fresh_until_unix_ms: Option<u64>,
    pub activity_profile_id: String,
    /// SS-3 (register §1.212): the task's written `loop_budget` items; an item the task does not
    /// write is absent and serializes as nothing at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_iteration_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runtime_ms: Option<u64>,
    #[serde(default)]
    pub urgency_milli: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionReasonChain {
    pub id: String,
    pub decision_id: String,
    pub reasons: Vec<DecisionReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyEvaluation {
    pub decisions: Vec<TaskDecision>,
    pub next_wake_unix_ms: Option<u64>,
    pub preload_hint: Option<PreloadHint>,
    pub dispatch_intents: Vec<DispatchIntent>,
    pub reason_chains: Vec<DecisionReasonChain>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyEvaluationError {
    code: Code,
    message: String,
    /// ISO-PE (#419): the refused input, when the check that refused it names it.
    input: Option<Box<PolicyInputRejection>>,
}

/// ISO-PE (#419): what an input check of the evaluation refused, as the values of its
/// `policy_evaluation_input_invalid`: which input and why, the fact key, instance, task or pool it
/// names, and for a time check the input's observation time and the evaluation's time. The
/// developer text stays in the error's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyInputRejection {
    pub input: PolicyInput,
    pub problem: PolicyInputProblem,
    pub fact_key: Option<String>,
    pub instance_id: Option<String>,
    pub task_id: Option<String>,
    pub pool_id: Option<String>,
    pub observed_at_unix_ms: Option<u64>,
    pub evaluated_at_unix_ms: Option<u64>,
}

impl PolicyInputRejection {
    pub(crate) fn new(input: PolicyInput, problem: PolicyInputProblem) -> Self {
        Self {
            input,
            problem,
            fact_key: None,
            instance_id: None,
            task_id: None,
            pool_id: None,
            observed_at_unix_ms: None,
            evaluated_at_unix_ms: None,
        }
    }

    fn fact_key(mut self, fact_key: &str) -> Self {
        self.fact_key = Some(fact_key.to_owned());
        self
    }

    fn instance<S: AsRef<str> + ?Sized>(mut self, instance_id: Option<&S>) -> Self {
        self.instance_id = instance_id.map(|instance_id| instance_id.as_ref().to_owned());
        self
    }

    fn task(mut self, task_id: &str) -> Self {
        self.task_id = Some(task_id.to_owned());
        self
    }

    fn pool(mut self, pool_id: &str) -> Self {
        self.pool_id = Some(pool_id.to_owned());
        self
    }

    /// The scope's instance, when the scope is one instance's.
    fn scope(self, scope: &ScopeSelector) -> Self {
        match scope {
            ScopeSelector::Instance { instance_id } => self.instance(Some(instance_id)),
            ScopeSelector::Server { .. } | ScopeSelector::Game { .. } => self,
        }
    }

    /// The outcome `outcome` with this rejection's values.
    fn values(&self, outcome: Outcome) -> Outcome {
        let mut outcome = outcome
            .policy_input(self.input)
            .policy_input_problem(self.problem);
        if let Some(fact_key) = &self.fact_key {
            outcome = outcome.fact_key(fact_key.as_str());
        }
        if let Some(instance_id) = &self.instance_id {
            outcome = outcome.instance_id(instance_id.as_str());
        }
        if let Some(task_id) = &self.task_id {
            outcome = outcome.task_id(task_id.as_str());
        }
        if let Some(pool_id) = &self.pool_id {
            outcome = outcome.pool_id(pool_id.as_str());
        }
        if let Some(observed) = self.observed_at_unix_ms {
            outcome = outcome.observed_at_unix_ms(observed);
        }
        if let Some(evaluated) = self.evaluated_at_unix_ms {
            outcome = outcome.evaluated_at_unix_ms(evaluated);
        }
        outcome
    }
}

impl PolicyEvaluationError {
    pub fn code(&self) -> Code {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// ISO-PE (#419): the refused input, when the check that refused it names it.
    pub fn input(&self) -> Option<&PolicyInputRejection> {
        self.input.as_deref()
    }

    /// ISO-PE (#419): the error as an outcome: its code, with the refused input's values when
    /// the check named it (`policy_evaluation_input_invalid` with `policy_input`,
    /// `policy_input_problem`, ...).
    pub fn outcome(&self) -> Outcome {
        let outcome = Outcome::new(self.code);
        match &self.input {
            Some(input) => input.values(outcome),
            None => outcome,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: PolicyCode::PolicyEvaluationInputInvalid.code(),
            message: message.into(),
            input: None,
        }
    }

    /// ISO-PE (#419): [`Self::invalid`] naming the input it refused.
    pub(crate) fn invalid_input(message: impl Into<String>, input: PolicyInputRejection) -> Self {
        Self {
            input: Some(Box::new(input)),
            ..Self::invalid(message)
        }
    }

    fn type_mismatch(message: impl Into<String>) -> Self {
        Self {
            code: PolicyCode::PolicyEvaluationFactTypeMismatch.code(),
            message: message.into(),
            input: None,
        }
    }

    pub(crate) fn overflow(message: impl Into<String>) -> Self {
        Self {
            code: PolicyCode::PolicyEvaluationNumericOverflow.code(),
            message: message.into(),
            input: None,
        }
    }

    fn score_overflow(message: impl Into<String>) -> Self {
        Self {
            code: PolicyCode::ScoreOverflow.code(),
            message: message.into(),
            input: None,
        }
    }

    fn selection_invalid(message: impl Into<String>) -> Self {
        Self {
            code: PolicyCode::SelectionPolicyInvalid.code(),
            message: message.into(),
            input: None,
        }
    }
}

impl fmt::Display for PolicyEvaluationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl Error for PolicyEvaluationError {}

pub type PolicyEvaluationResult<T> = Result<T, PolicyEvaluationError>;

/// Derives pool values from the very same scoped fact projection; never persists a balance.
pub fn project_fact_pools(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
) -> EvaluationResources {
    project_fact_pools_with_readings(catalog, facts, resources, &GivenPoolReadings::default())
}

/// #455 P2 (register §1.505, ruling 5): [`project_fact_pools`] with the readings the host
/// computed for the pools read from rows of a list. Such a pool's number goes where a fact pool's
/// projected reading goes: a snapshot of the number, observed when the list was, for a reading the
/// host computed and the pool can hold (as a fact reading's value must be: within a constant
/// capacity), none otherwise; a caller's snapshot of the pool is dropped as every `ledger_fact`
/// pool's. Without such a pool the projection is [`project_fact_pools`]'s, byte for byte.
pub fn project_fact_pools_with_readings(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    readings: &GivenPoolReadings,
) -> EvaluationResources {
    let mut projected = resources.clone();
    for pool in &catalog.catalog().pools.pools {
        if pool.value_source.is_static() {
            continue;
        }
        projected.pools.retain(|value| value.pool_id != pool.id);
        if let ObservationRef::ListRows { .. } = &pool.observation {
            if let Some(read) = readings
                .read(pool)
                .filter(|read| usable_pool_value(pool, read.value))
            {
                projected.pools.push(PoolValueSnapshot {
                    pool_id: pool.id.clone(),
                    value: read.value,
                    observed_at_unix_ms: read.observed_at_unix_ms,
                });
            }
            continue;
        }
        if let Some(observation) = pool_fact(pool, facts)
            && let FactValue::Integer(value) = observation.value
            && usable_pool_reading(pool, value)
            && let Ok(value) = u64::try_from(value)
        {
            projected.pools.push(PoolValueSnapshot {
                pool_id: pool.id.clone(),
                value,
                observed_at_unix_ms: observation.observed_at_unix_ms,
            });
        }
    }
    projected
        .pools
        .sort_by(|left, right| left.pool_id.cmp(&right.pool_id));
    projected
}

fn pool_fact<'a>(pool: &PoolSpec, facts: &'a EvaluationFacts) -> Option<&'a ObservedFact> {
    let crate::PoolValueSource::LedgerFact {
        minimum_confidence_milli,
    } = pool.value_source
    else {
        return None;
    };
    // #455 P1 (register §1.504): a `list_rows` pool reads no fact of its own; #455 P2: the host
    // gives it its reading ([`GivenPoolReadings`]), and a caller's snapshot of it is not read.
    let ObservationRef::Fact { fact_key } = &pool.observation else {
        return None;
    };
    facts.facts.iter().find(|fact| {
        fact.scope == pool.scope
            && fact.fact_key == *fact_key
            && fact.confidence_milli >= minimum_confidence_milli
    })
}

/// The observation time and the expiry of the record a `ledger_fact` pool's value is read from:
/// its own fact's ([`pool_fact`]); #455 P2: for a pool read from rows of a list, the list's, as
/// the host gave them (`given`). `None` without one (and for a static pool).
fn pool_record_times(
    pool: &PoolSpec,
    facts: &EvaluationFacts,
    given: &GivenPoolReadings,
) -> Option<(u64, Option<u64>)> {
    match &pool.observation {
        ObservationRef::ListRows { .. } => given
            .read(pool)
            .map(|read| (read.observed_at_unix_ms, read.expires_at_unix_ms)),
        ObservationRef::Fact { .. } | ObservationRef::Outcome { .. } => {
            pool_fact(pool, facts).map(|fact| (fact.observed_at_unix_ms, fact.expires_at_unix_ms))
        }
    }
}

/// Whether the integer `value` read for `pool` is a usable pool value: within `0..=capacity`
/// for a constant capacity, and (#386 CF-5) any non-negative integer for a capacity read from a
/// fact, since a reading above it stays as read.
fn usable_pool_reading(pool: &PoolSpec, value: i64) -> bool {
    u64::try_from(value).is_ok_and(|value| usable_pool_value(pool, value))
}

/// [`usable_pool_reading`] of a non-negative `value` (#455 P2: a sum the host computed).
fn usable_pool_value(pool: &PoolSpec, value: u64) -> bool {
    pool.capacity
        .constant()
        .is_none_or(|capacity| value <= capacity)
}

/// #386 CF-5: the capacity a pool's value is held to at one evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PoolBound {
    /// A `capacity` written as a number: a value above it is refused, as before CF-5.
    Constant(u64),
    /// A `capacity` read from its fact, and the end of that reading's freshness: a value above
    /// it stays as read, and regeneration stops at it.
    Read {
        capacity: u64,
        fresh_until: Option<u64>,
    },
}

impl PoolBound {
    pub(crate) fn capacity(self) -> u64 {
        match self {
            Self::Constant(capacity) | Self::Read { capacity, .. } => capacity,
        }
    }

    pub(crate) fn fresh_until(self) -> Option<u64> {
        match self {
            Self::Constant(_) => None,
            Self::Read { fresh_until, .. } => fresh_until,
        }
    }
}

/// #386 CF-5: the capacity of `pool` at `time`. A constant is itself. A capacity fact is read in
/// the pool's own scope as the pool reads its value: with at least the pool's minimum confidence
/// (above 0 for a static snapshot pool), not past its own expiry, holding an integer; the capacity
/// is that integer plus the reference's offset, and must be positive. Otherwise why it gives none,
/// as an `unknown_reason`: `fact_missing`, `fact_low_confidence`, `fact_expired`, or
/// `type_mismatch` (no integer, or no positive capacity). There is no constant to fall back on.
pub(crate) fn pool_bound(
    pool: &PoolSpec,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> Result<PoolBound, UnknownReason> {
    let reference = match &pool.capacity {
        PoolCapacity::Constant(capacity) => return Ok(PoolBound::Constant(*capacity)),
        PoolCapacity::Fact(reference) => reference,
    };
    let Some(fact) = facts
        .facts
        .iter()
        .find(|fact| fact.scope == pool.scope && fact.fact_key == reference.fact_key)
    else {
        return Err(UnknownReason::FactMissing);
    };
    let minimum_confidence = match pool.value_source {
        crate::PoolValueSource::LedgerFact {
            minimum_confidence_milli,
        } => minimum_confidence_milli.max(1),
        crate::PoolValueSource::StaticSnapshot => 1,
    };
    if fact.confidence_milli < minimum_confidence {
        return Err(UnknownReason::FactLowConfidence);
    }
    if fact
        .expires_at_unix_ms
        .is_some_and(|expiry| time.unix_ms > expiry)
    {
        return Err(UnknownReason::FactExpired);
    }
    let FactValue::Integer(value) = fact.value else {
        return Err(UnknownReason::TypeMismatch);
    };
    match u64::try_from(i128::from(value) + i128::from(reference.offset)) {
        Ok(capacity) if capacity >= 1 => Ok(PoolBound::Read {
            capacity,
            fresh_until: fact.expires_at_unix_ms,
        }),
        _ => Err(UnknownReason::TypeMismatch),
    }
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 22): the capacity `pool`
/// is held to at `time`, read as an evaluation reads it ([`pool_bound`]): the number its catalog
/// writes, or the one its capacity fact gives, `capacity_fact` being that fact's record in the
/// pool's own scope when the caller's store holds one. `None` when the fact gives no capacity.
pub fn pool_capacity_with(
    pool: &PoolSpec,
    capacity_fact: Option<ObservedFact>,
    time: EvaluationTime,
) -> Option<u64> {
    let facts = EvaluationFacts {
        ledger_position: 0,
        fact_snapshot_id: String::new(),
        facts: capacity_fact.into_iter().collect(),
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: Vec::new(),
        priority_offsets: Vec::new(),
    };
    pool_bound(pool, &facts, time).ok().map(PoolBound::capacity)
}

/// A pool's value at one evaluation: its snapshot and (#386 CF-5) the capacity it is held to.
/// Workflow #522 BOOK-B4a-2: one read from a resource book holds its own snapshot, observed when the
/// row was last set.
#[derive(Debug, Clone)]
pub(crate) struct PoolReading<'a> {
    pub(crate) snapshot: Cow<'a, PoolValueSnapshot>,
    pub(crate) bound: PoolBound,
}

/// Workflow #522 BOOK-B4a-2: what the row in force of a pool's key gives beside the record's own
/// reading.
#[derive(Debug, Clone)]
struct BookedPool<'a> {
    /// The booked value: what every reader but a spending gate reads.
    read: PoolReading<'a>,
    /// The spendable value ([`GivenBookState::in_force`]).
    spendable: PoolReading<'a>,
    /// Whether the lines, which count every dispatch on the instance, read the spendable value, the
    /// lower of the two ([`PoolValues::with_spending`]).
    spends: bool,
    /// Fix round 1: the tasks, by id, whose reserve on the pool reads the spendable value: the lower
    /// of the two by the reserves' own count, which leaves the task's own dispatch out.
    reserved_by: BTreeSet<String>,
    /// Workflow #522 BOOK-B4b-3: whether the row covers the runs before it
    /// ([`GivenBooks::give_covering`]).
    covers: bool,
}

/// Workflow #522 BOOK-B4b-3: the two amounts of a covering row, which say to a spending gate that holds
/// a candidate whether a reading would lift the hold ([`PoolValues::covering_row`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CoveringAmounts<'v, 'a> {
    /// The row's amount without a gain no reading showed, which a spending gate may count on: the
    /// spendable value.
    pub(crate) without_gain: &'v PoolReading<'a>,
    /// The row's amount with such a gain, which only a reading makes good: the booked value.
    pub(crate) with_gain: &'v PoolReading<'a>,
}

/// The pool values an evaluation reads ([`evaluation_pool_values`]), by pool id, and (#455 P2)
/// the readings the host gave the pools read from rows of a list, as the timeline's resets leave
/// them, which every reader of such a pool's freshness or unknown reason reads. Workflow #522
/// BOOK-B4a-2: a reader says whether it spends: [`Self::spend`] is what a gate that lets a run
/// spend may count on, [`Self::read`] what every other reader reads.
pub(crate) struct PoolValues<'a> {
    /// Each pool's own reading, its record's: a pool without one has no value for any reader.
    values: BTreeMap<&'a str, PoolReading<'a>>,
    /// Workflow #522 BOOK-B4a-2: of those, the pools whose key has a row in force.
    booked: BTreeMap<&'a str, BookedPool<'a>>,
    given: &'a GivenPoolReadings,
    /// #477 LF-1 (register §1.509): the pools whose current reading a run handed a `run_cap` does
    /// not show ([`HandedRuns`]): unknown, `fact_stale`. #455 RR3c (register §1.543): and those the
    /// production told under a goal's gap since their reading left unread (#455 RR3d, register
    /// §1.548: summed over the dispatches since the reading). Workflow #522 BOOK-B4a-2: and those
    /// whose key's row stopped.
    unread: BTreeSet<&'a str>,
    /// Workflow #522 BOOK-B4a-2: of those, the pools whose key's row stopped: their record is
    /// current, and what they hold less than it says is not known.
    stopped: BTreeSet<&'a str>,
    /// #455 RR3c: the pools the production told under a goal's gap since their reading left
    /// unread ([`produced_unread`]), which a resource target's observation of its pool reads too.
    /// Workflow #522 BOOK-B4a-2: and those whose key's row stopped.
    produced: BTreeSet<String>,
}

impl<'a> PoolValues<'a> {
    /// The value of the pool `pool_id` for a reader that lets no run spend, when the evaluation
    /// reads one: a predicate, the ranking, whether an amount is known. Workflow #522 BOOK-B4a-2:
    /// the booked value of a pool whose key has a row in force, its record's reading otherwise.
    pub(crate) fn read(&self, pool_id: &str) -> Option<&PoolReading<'a>> {
        let own = self.values.get(pool_id)?;
        Some(self.booked.get(pool_id).map_or(own, |booked| &booked.read))
    }

    /// The value of the pool `pool_id` for a gate that lets a run spend and counts every dispatch on
    /// the instance its reading does not show, when the evaluation reads one: the pools' lines, the
    /// lines a person sets, and what they tell a dispatch it may spend. Workflow #522 BOOK-B4a-2:
    /// its record's reading, or its row's spendable value where that leaves less
    /// ([`Self::with_spending`]).
    pub(crate) fn spend(&self, pool_id: &str) -> Option<&PoolReading<'a>> {
        self.spending(pool_id, self.spends_book(pool_id))
    }

    /// Workflow #522 BOOK-B4a-2 fix round 1: [`Self::spend`] for the reserve the task `task_id`
    /// writes on the pool `pool_id` and the spend values read from it, which count the dispatches of
    /// the instance's other tasks alone.
    pub(crate) fn reserve(&self, pool_id: &str, task_id: &str) -> Option<&PoolReading<'a>> {
        self.spending(pool_id, self.reserves_book(pool_id, task_id))
    }

    /// Workflow #522 BOOK-B4a-2 fix round 1: of the two readings a spending gate chooses between, the
    /// row's spendable value (`by_row`, where the pool's key has a row in force) or the record's.
    fn spending(&self, pool_id: &str, by_row: bool) -> Option<&PoolReading<'a>> {
        let own = self.values.get(pool_id)?;
        Some(
            self.booked
                .get(pool_id)
                .filter(|_| by_row)
                .map_or(own, |booked| &booked.spendable),
        )
    }

    /// Workflow #522 BOOK-B4a-2: whether [`Self::read`] gives the pool `pool_id` its booked value.
    fn reads_book(&self, pool_id: &str) -> bool {
        self.values.contains_key(pool_id) && self.booked.contains_key(pool_id)
    }

    /// Workflow #522 BOOK-B4a-2: whether [`Self::spend`] gives the pool `pool_id` its row's
    /// spendable value.
    pub(crate) fn spends_book(&self, pool_id: &str) -> bool {
        self.values.contains_key(pool_id)
            && self.booked.get(pool_id).is_some_and(|booked| booked.spends)
    }

    /// Workflow #522 BOOK-B4a-2 fix round 1: whether [`Self::reserve`] gives the reserve of the task
    /// `task_id` on the pool `pool_id` its row's spendable value.
    fn reserves_book(&self, pool_id: &str, task_id: &str) -> bool {
        self.values.contains_key(pool_id)
            && self
                .booked
                .get(pool_id)
                .is_some_and(|booked| booked.reserved_by.contains(task_id))
    }

    /// Workflow #522 BOOK-B4b-3 (the coordinator's rulings of 12-26 on B4b, question 3;
    /// `contracts/scheduling/README.md`, "Fact Refresh", *A hold its row would lift*): the two amounts of
    /// the row of the pool `pool_id`'s key, where it covers the runs before it. No gate lets anything
    /// through by them: it takes [`Self::spend`] or [`Self::reserve`], the lower of the record's reading
    /// and the row's amount without a gain no reading showed. One that holds a candidate asks for the
    /// key's reading where either of them would let it pass ([`LiftingReads`]). `None` for every other
    /// pool.
    pub(crate) fn covering_row(&self, pool_id: &str) -> Option<CoveringAmounts<'_, 'a>> {
        self.values.get(pool_id)?;
        let booked = self.booked.get(pool_id).filter(|row| row.covers)?;
        Some(CoveringAmounts {
            without_gain: &booked.spendable,
            with_gain: &booked.read,
        })
    }

    /// Workflow #522 BOOK-B4a-2: whether the pool `pool_id` is unknown because its key's row stopped,
    /// though its record is current.
    pub(crate) fn stopped(&self, pool_id: &str) -> bool {
        self.stopped.contains(pool_id)
    }

    /// Why the pool `pool` has no value at `time`, as every reader names it: #477 LF-1,
    /// `fact_stale` while a run handed a `run_cap` that its reading does not show makes it
    /// unknown; otherwise its observation's own reason (a fact pool's record, Workflow #390
    /// POOL-1; #455 P2, the reading the host gave a pool read from rows of a list). Workflow #522
    /// BOOK-B4a-2: `fact_stale` too while its key's row is stopped. `None` for a
    /// pool observed through an outcome and for a usable record.
    pub(crate) fn unknown_reason(
        &self,
        pool: &PoolSpec,
        facts: &EvaluationFacts,
        time: EvaluationTime,
    ) -> Option<UnknownReason> {
        if self.unread.contains(pool.id.as_str()) {
            return Some(UnknownReason::FactStale);
        }
        match &pool.observation {
            ObservationRef::Fact { fact_key } => {
                live_pool_unknown_reason(pool, fact_key, facts, time)
            }
            ObservationRef::ListRows { .. } => self.given.unknown_reason(pool, time),
            ObservationRef::Outcome { .. } => None,
        }
    }

    /// Every reading of every pool, by pool id. Workflow #522 BOOK-B4a-2: of a pool whose key has a
    /// row in force its record's own, its booked and its spendable one, whichever a reader takes.
    fn readings(&self) -> impl Iterator<Item = (&'a str, &PoolReading<'a>)> {
        self.values.iter().flat_map(move |(&pool_id, own)| {
            let booked = self
                .booked
                .get(pool_id)
                .into_iter()
                .flat_map(|booked| [&booked.read, &booked.spendable]);
            std::iter::once(own)
                .chain(booked)
                .map(move |reading| (pool_id, reading))
        })
    }

    /// #455 P2: the readings given to the pools read from rows of a list.
    pub(crate) fn given(&self) -> &'a GivenPoolReadings {
        self.given
    }

    /// #455 RR3c (register §1.543): the pools the production told under a goal's gap since their
    /// reading left unread, by pool id ([`produced_unread`]).
    pub(crate) fn produced(&self) -> &BTreeSet<String> {
        &self.produced
    }
}

/// The pool values an evaluation reads: a static pool's, or a live pool's while the record it
/// reads is current. #386 CF-5: each with the capacity it is held to; a pool whose capacity fact
/// gives no capacity has no value, and its `resource_projection` is Unknown with that fact's
/// reason ([`resource_suggestion`]). #455 P2: a pool read from rows of a list is current while the
/// list its reading was computed from is (`given`, as the timeline's resets leave it). Workflow #522
/// BOOK-B4a-2: a pool whose key's row stopped has no value while its record is current
/// ([`PoolValues::unknown_reason`]: `fact_stale`), and one whose key has a row in force has the
/// row's readings beside its own, held to the same capacity.
fn evaluation_pool_values<'a>(
    pool_specs: &BTreeMap<&str, &PoolSpec>,
    resources: &'a EvaluationResources,
    facts: &EvaluationFacts,
    given: &'a GivenPoolReadings,
    time: EvaluationTime,
) -> PoolValues<'a> {
    let mut values = BTreeMap::new();
    let mut booked = BTreeMap::new();
    let mut stopped = BTreeSet::new();
    for snapshot in &resources.pools {
        let pool_id = snapshot.pool_id.as_str();
        let Some(pool) = pool_specs.get(pool_id) else {
            continue;
        };
        let current = pool.value_source.is_static()
            || pool_record_times(pool, facts, given).is_some_and(|(observed, expiry)| {
                observed <= time.unix_ms && expiry.is_none_or(|expiry| time.unix_ms <= expiry)
            });
        if !current {
            continue;
        }
        let book = pool_book(pool, facts, given);
        if let Some(GivenBookState::Stopped { .. }) = book {
            stopped.insert(pool_id);
            continue;
        }
        let Ok(bound) = pool_bound(pool, facts, time) else {
            continue;
        };
        if let Some(GivenBookState::InForce {
            value,
            spendable,
            as_of_unix_ms,
        }) = book
        {
            let set_to = |value| PoolReading {
                snapshot: Cow::Owned(PoolValueSnapshot {
                    pool_id: snapshot.pool_id.clone(),
                    value,
                    observed_at_unix_ms: as_of_unix_ms,
                }),
                bound,
            };
            booked.insert(
                pool_id,
                BookedPool {
                    read: set_to(value),
                    spendable: set_to(spendable),
                    spends: false,
                    reserved_by: BTreeSet::new(),
                    covers: pool_fact(pool, facts)
                        .is_some_and(|fact| given.books.covering_since(fact).is_some()),
                },
            );
        }
        values.insert(
            pool_id,
            PoolReading {
                snapshot: Cow::Borrowed(snapshot),
                bound,
            },
        );
    }
    PoolValues {
        values,
        booked,
        given,
        unread: stopped.clone(),
        stopped,
        produced: BTreeSet::new(),
    }
}

/// Workflow #522 BOOK-B4a-2: what the row of the key `pool` is read from says on the record the
/// pool's value is read from ([`pool_fact`], [`GivenBooks::on`]). `None` for a pool read from
/// anything else, and at once where no instance's books are in use.
fn pool_book(
    pool: &PoolSpec,
    facts: &EvaluationFacts,
    given: &GivenPoolReadings,
) -> Option<GivenBookState> {
    if given.books.is_empty() {
        return None;
    }
    given.books.on(pool_fact(pool, facts)?)
}

impl<'a> PoolValues<'a> {
    /// #477 LF-1 (register §1.509; `contracts/scheduling/README.md`, "Pool lines", "At each
    /// evaluation"): these values less every pool read from a fact or from rows of a list whose
    /// current reading misses a run that was handed a `run_cap` (`handed`, of a task of `tasks`
    /// that consumes the pool: not ended, or ended after the reading was observed). Such a pool is
    /// unknown, `fact_stale`, for every reader of the evaluation ([`Self::unknown_reason`]), until
    /// a reading observed at or after that run's end. #455 RR3c (register §1.543): less every pool
    /// the production told under a goal's gap since its reading left unread ([`produced_unread`],
    /// kept as [`Self::produced`]); a pool both name is unread once. Workflow #522 BOOK-B4b-3: a run
    /// the row of the pool's key covers at `time` leaves it unread by neither ([`covered`]); `runs`
    /// are each pair's latest dispatch, as the inputs hold them.
    fn without_unshown(
        mut self,
        pool_specs: &BTreeMap<&str, &PoolSpec>,
        facts: &EvaluationFacts,
        (tasks, runs): (&[TaskSpec], &[TaskRuntimeSnapshot]),
        handed: &HandedRuns,
        time: EvaluationTime,
    ) -> Self {
        let produced = produced_unread(
            pool_specs.values().copied(),
            facts,
            self.given,
            (tasks, runs),
            handed,
            time,
        );
        let unshown = self
            .values
            .keys()
            .copied()
            .filter(|pool_id| {
                produced.contains(*pool_id)
                    || pool_specs.get(pool_id).is_some_and(|pool| {
                        let covering =
                            CoveringRow::of(pool, facts, self.given, (tasks, runs), time);
                        read_pool(pool)
                            && pool_record_times(pool, facts, self.given).is_some_and(
                                |(observed, _)| {
                                    let pool_id = pool.id.as_str();
                                    handed.consumed_unshown(
                                        tasks,
                                        pool_id,
                                        observed,
                                        covering.as_ref(),
                                    )
                                },
                            )
                    })
            })
            .collect::<Vec<_>>();
        for pool_id in unshown {
            self.values.remove(pool_id);
            self.booked.remove(pool_id);
            self.unread.insert(pool_id);
        }
        self.produced = produced;
        self
    }

    /// Workflow #522 BOOK-B4a-2 (the coordinator's rulings of 12-26, ruling 1;
    /// `contracts/scheduling/README.md`, "Pool lines"): decides, for each pool whose key has a row in
    /// force, which reading the spending gates take ([`Self::spend`]): of the amounts the pools'
    /// lines read from each (the value projected to the evaluation's time less the consumption
    /// dispatched on the instance at or after it was set, [`capped::amount_on`]), the row's
    /// spendable value where it leaves less than the record's reading. The record's reading alone
    /// counts one dispatch of a task since it, however many runs of it were booked on it; the row's
    /// counts every booked one. Fix round 1: a reserve leaves its own task's dispatch out of that
    /// consumption, so it takes the lower of the two counted that way, by each task that reserves
    /// the pool ([`Self::reserve`]): compared by the lines' count, a run booked on the row and not
    /// shown by the record would leave the two equal, and the reserve would then add that run back
    /// to the record's.
    fn with_spending(
        mut self,
        pool_specs: &BTreeMap<&str, &PoolSpec>,
        tasks: &[TaskSpec],
        states: &[TaskRuntimeSnapshot],
        amounts: &ConsumptionAmounts,
        time: EvaluationTime,
    ) -> PolicyEvaluationResult<Self> {
        for (pool_id, booked) in &mut self.booked {
            let (Some(pool), Some(own)) = (pool_specs.get(pool_id), self.values.get(pool_id))
            else {
                continue;
            };
            let ScopeSelector::Instance { instance_id } = &pool.scope else {
                continue;
            };
            // Whether the row leaves less, the dispatch of the task `apart` left out of both.
            let row_leaves_less = |apart: Option<&str>| -> PolicyEvaluationResult<bool> {
                let left = |reading: &PoolReading<'_>| -> PolicyEvaluationResult<Option<i128>> {
                    let amount = capped::amount_on(
                        pool,
                        reading,
                        (instance_id, states),
                        |task_id| {
                            tasks
                                .iter()
                                .find(|task| task.id == task_id && apart != Some(task_id))
                        },
                        amounts,
                        time,
                    )?;
                    Ok(amount.map(capped::PoolAmount::reading))
                };
                Ok(match (left(&booked.spendable)?, left(own)?) {
                    (Some(by_book), Some(by_record)) => by_book < by_record,
                    _ => false,
                })
            };
            let spends = row_leaves_less(None)?;
            let mut reserved_by = BTreeSet::new();
            for task in tasks {
                let reserves = task
                    .reserves
                    .iter()
                    .flatten()
                    .any(|reserve| reserve.pool_id == *pool_id);
                if reserves && row_leaves_less(Some(task.id.as_str()))? {
                    reserved_by.insert(task.id.clone());
                }
            }
            booked.spends = spends;
            booked.reserved_by = reserved_by;
        }
        Ok(self)
    }
}

/// #477 LF-1 and #455 RR3c: whether `pool` is read from a fact or from rows of a list, not a
/// static value: the pools a run can leave unread.
fn read_pool(pool: &PoolSpec) -> bool {
    !pool.value_source.is_static()
        && matches!(
            pool.observation,
            ObservationRef::Fact { .. } | ObservationRef::ListRows { .. }
        )
}

/// #455 RR3c (register §1.543; `contracts/scheduling/README.md`, "Pool lines", "At each
/// evaluation"): the pools of `pools` read from a fact or from rows of a list whose current
/// reading, in `facts` and `given` as an evaluation projects them, misses the production told
/// under a goal's gap on the pool by the runs noted in `handed` (#455 RR3d, register §1.548:
/// summed over those that have not ended, or ended after the reading was observed, in the order
/// of their admission, [`HandedRuns::produced_unshown`]), by pool id. The one judgement its
/// readers take: the evaluation's pool values ([`PoolValues::without_unshown`]), a resource
/// target's observation of its pool (`crate::resource_targets::resolve_instance_targets`) and the
/// holdings of the needs computed from the records ([`crate::NeedsProjection`]). Workflow #522
/// BOOK-B4a-2: and the pools whose key's row stopped (`given`), for the same readers. BOOK-B4b-3: but
/// for what the runs the row of the pool's key covers at `time` were told ([`covered`]), by the
/// catalog's `tasks` and the inputs' `runs`, each pair's latest dispatch.
pub(crate) fn produced_unread<'p>(
    pools: impl IntoIterator<Item = &'p PoolSpec>,
    facts: &EvaluationFacts,
    given: &GivenPoolReadings,
    (tasks, runs): (&[TaskSpec], &[TaskRuntimeSnapshot]),
    handed: &HandedRuns,
    time: EvaluationTime,
) -> BTreeSet<String> {
    pools
        .into_iter()
        .filter(|pool| {
            let stopped = || {
                matches!(
                    pool_book(pool, facts, given),
                    Some(GivenBookState::Stopped { .. })
                )
            };
            read_pool(pool)
                && (stopped()
                    || pool_record_times(pool, facts, given).is_some_and(|(observed, _)| {
                        let covering = CoveringRow::of(pool, facts, given, (tasks, runs), time);
                        handed.produced_unshown(tasks, &pool.id, observed, covering.as_ref())
                    }))
        })
        .map(|pool| pool.id.clone())
        .collect()
}

/// #486 ASLEEP-2 (register §1.506, ruling 7): the next projection step of each regenerating pool
/// an evaluation of `facts` and `resources` at `time` reads (the step a pool below its capacity
/// gains its next amount at), as the evaluation itself finds them: from the pool values it reads
/// (`evaluation_pool_values`, over the facts as the timeline's resets leave them). A
/// `resource_projection` predicate names that step as its wake, and so does the benefit of a
/// judged candidate that consumes such a pool: it is when the evaluation reads the pool again, no
/// time a task is due. The Runtime's idle plan reads them to tell such a wake from one a time
/// names. Empty when no pool the evaluation reads regenerates. #455 P2: with the readings the
/// host gave the pools read from rows of a list (`readings`), as the evaluation reads them.
/// Workflow #522 BOOK-B4a-2: of a pool whose key has a row in force the next step of each of its
/// readings, since a predicate wakes at the booked one's and a spending gate at the one it takes.
pub fn pool_projection_steps(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    readings: &GivenPoolReadings,
    time: EvaluationTime,
) -> PolicyEvaluationResult<BTreeSet<u64>> {
    let effective = project_time_validity(catalog, facts, time)?;
    let given = project_given_validity(catalog, readings, &facts.instances, time)?;
    let pool_specs: BTreeMap<&str, &PoolSpec> = catalog
        .catalog()
        .pools
        .pools
        .iter()
        .map(|pool| (pool.id.as_str(), pool))
        .collect();
    let mut steps = BTreeSet::new();
    let values = evaluation_pool_values(&pool_specs, resources, &effective, &given, time);
    for (pool_id, reading) in values.readings() {
        let Some(spec) = pool_specs.get(pool_id) else {
            continue;
        };
        if let Some(step) =
            next_pool_projection_change(spec, reading.bound, &reading.snapshot, time.unix_ms)?
        {
            steps.insert(step);
        }
    }
    Ok(steps)
}

/// The facts as the timeline's resets leave them at `time`: an observation of a key an event
/// invalidates (`TimelineEvent::invalidates_key`) at or before the event's latest occurrence is
/// removed, and a task whose settled run is that old loses its `terminal_state` and
/// `completed_window` here. Workflow #411 P19: the task's own last result stays in the input; the
/// evaluation reads it there for the task's own edges (`evaluate_predicate`'s `task_state`).
/// #503 RST-C (0.12.107; register §1.568): an outcome or a settled run of an instance's composed
/// copy is matched by its key and by its key in the file's id ([`copy_file_id`]); a fact by its
/// key alone, as before.
pub(crate) fn project_time_validity(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> PolicyEvaluationResult<EvaluationFacts> {
    let resets = timeline_resets(catalog, time)?;
    let validity = |scope: &ScopeSelector, key: &str, observed: u64, expiry: &mut Option<u64>| {
        survives_resets(&resets, &facts.instances, scope, key, observed, expiry)
    };
    let mut projected = facts.clone();
    projected.facts.retain_mut(|fact| {
        validity(
            &fact.scope,
            &fact.fact_key,
            fact.observed_at_unix_ms,
            &mut fact.expires_at_unix_ms,
        )
    });
    projected.outcomes.retain_mut(|outcome| {
        let file_key = copy_file_id(
            catalog,
            &facts.instances,
            &outcome.task_id,
            &outcome.instance_id,
        )
        .map(|file_id| format!("outcome.{file_id}.{}", outcome.outcome_key));
        survives_resets_in_forms(
            &resets,
            &facts.instances,
            &ScopeSelector::Instance {
                instance_id: outcome.instance_id.clone(),
            },
            &format!("outcome.{}.{}", outcome.task_id, outcome.outcome_key),
            file_key.as_deref(),
            outcome.observed_at_unix_ms,
            &mut outcome.expires_at_unix_ms,
        )
    });
    for state in &mut projected.tasks {
        if state.completed_window.as_ref().is_some_and(|completed| {
            let file_key = copy_file_id(
                catalog,
                &facts.instances,
                &state.task_id,
                &state.instance_id,
            )
            .map(|file_id| format!("task.{file_id}.terminal_state"));
            !survives_resets_in_forms(
                &resets,
                &facts.instances,
                &ScopeSelector::Instance {
                    instance_id: state.instance_id.clone(),
                },
                &format!("task.{}.terminal_state", state.task_id),
                file_key.as_deref(),
                completed.completed_at_unix_ms,
                &mut None,
            )
        }) {
            state.completed_window = None;
            state.terminal_state = None;
        }
    }
    Ok(projected)
}

/// #503 RST-C (0.12.107; register §1.568; `contracts/scheduling/README.md`, "Runtime
/// Enforcement"): the id the game root's files give the task `task_id` of an outcome or a settled
/// run observed on the instance `instance_id`, when the task is that instance's composed copy
/// `<id>@<instance_id>`: `<id>`, by which a reset's key prefix names the rule. `None` for every
/// other task: an id without `@`, a copy of another instance, and an `@` id beside a task `<id>`
/// of `catalog` that runs on the same instance (the composer never puts a copy beside the item it
/// copies; there the file's id names that task, as a target's resource names the pool of that
/// id, #503 GOAL-1).
fn copy_file_id<'a>(
    catalog: &CompiledCatalog,
    instances: &[InstanceSnapshot],
    task_id: &'a str,
    instance_id: &str,
) -> Option<&'a str> {
    let file_id = task_id
        .strip_suffix(instance_id)?
        .strip_suffix('@')
        .filter(|id| !id.is_empty())?;
    let observed = ScopeSelector::Instance {
        instance_id: instance_id.to_owned(),
    };
    let beside = catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .any(|task| task.id == file_id && scope_covers(&task.scope, &observed, instances));
    (!beside).then_some(file_id)
}

/// The timeline events that invalidate fact prefixes, each with its latest occurrence at or
/// before an evaluation's time and its next one (`invalidation_occurrences`).
pub(crate) type TimelineResets<'a> = Vec<(&'a TimelineEvent, (Option<u64>, Option<u64>))>;

/// The resets of `catalog`'s timeline at `time` ([`TimelineResets`]). Workflow #455 RR3: a
/// progress list's freshness reads them too (`NeedsProjection::list_freshness`).
pub(crate) fn timeline_resets(
    catalog: &CompiledCatalog,
    time: EvaluationTime,
) -> PolicyEvaluationResult<TimelineResets<'_>> {
    catalog
        .catalog()
        .timeline
        .events
        .iter()
        .filter(|event| !event.invalidates_fact_prefixes.is_empty())
        .map(|event| Ok((event, invalidation_occurrences(event, time)?)))
        .collect::<PolicyEvaluationResult<TimelineResets<'_>>>()
}

/// Whether an observation of `key` in `scope` made at `observed` survives `resets`: a reset that
/// covers the scope and invalidates the key, at or after the observation, removes it; the next
/// occurrence of every such reset bounds its `expiry`. The one rule [`project_time_validity`]
/// applies to a fact, an outcome and a task's settled run, and (#455 P2) [`project_given_validity`]
/// to a list a pool's reading was computed from; Workflow #455 RR3: and to a progress list
/// (`NeedsProjection::list_freshness`).
pub(crate) fn survives_resets(
    resets: &TimelineResets<'_>,
    instances: &[InstanceSnapshot],
    scope: &ScopeSelector,
    key: &str,
    observed: u64,
    expiry: &mut Option<u64>,
) -> bool {
    survives_resets_in_forms(resets, instances, scope, key, None, observed, expiry)
}

/// [`survives_resets`] of an observation known by `key` and, when given, by `file_key` too: #503
/// RST-C (0.12.107; register §1.568), an instance copy's outcome or settled run, keyed by the
/// file's id ([`copy_file_id`]). An event covers it when one of its invalidated prefixes is a
/// prefix of either key, and keeps it when one of its excluded prefixes is
/// (`TimelineEvent::invalidates_either_key`); the event's scope is judged as for every
/// observation.
fn survives_resets_in_forms(
    resets: &TimelineResets<'_>,
    instances: &[InstanceSnapshot],
    scope: &ScopeSelector,
    key: &str,
    file_key: Option<&str>,
    observed: u64,
    expiry: &mut Option<u64>,
) -> bool {
    for (event, (latest, next)) in resets {
        // Workflow #411 P19: a key below one of the event's `excludes_fact_prefixes` keeps
        // its observation through the event.
        if !scope_covers(&event.scope, scope, instances)
            || !event.invalidates_either_key(key, file_key)
        {
            continue;
        }
        // Millisecond timestamps cannot order an observation at the reset instant.
        if latest.is_some_and(|at| observed <= at) {
            return false;
        }
        *expiry = min_wake(*expiry, next.and_then(|at| at.checked_sub(1)));
    }
    true
}

/// #455 P2 (register §1.505, ruling 3): the readings the host gave the pools read from rows of a
/// list as the timeline's resets leave them at `time`, by the rule a fact obeys
/// ([`survives_resets`], the list's key in its pool's scope, at the list's observation time): a
/// reading whose list a reset invalidated is gone, and the pool reads as one whose list is missing
/// (`fact_missing`); a reset still to come bounds its expiry. Workflow #522 BOOK-B4a-2: and the
/// resource books given with them ([`GivenBooks::project`]).
pub(crate) fn project_given_validity(
    catalog: &CompiledCatalog,
    readings: &GivenPoolReadings,
    instances: &[InstanceSnapshot],
    time: EvaluationTime,
) -> PolicyEvaluationResult<GivenPoolReadings> {
    let mut projected = readings.clone();
    if projected.is_empty() {
        return Ok(projected);
    }
    let resets = timeline_resets(catalog, time)?;
    for reading in projected.readings.values_mut() {
        let scope = ScopeSelector::Instance {
            instance_id: reading.instance_id.clone(),
        };
        let GivenReadingState::Read {
            observed_at_unix_ms,
            expires_at_unix_ms,
            ..
        } = &mut reading.state
        else {
            continue;
        };
        if !survives_resets(
            &resets,
            instances,
            &scope,
            &reading.fact_key,
            *observed_at_unix_ms,
            expires_at_unix_ms,
        ) {
            reading.state = GivenReadingState::Unknown(ListRowsUnknown::FactMissing);
        }
    }
    projected.books.project(catalog, &resets, instances);
    Ok(projected)
}

fn scope_covers(
    scope: &ScopeSelector,
    observed: &ScopeSelector,
    instances: &[InstanceSnapshot],
) -> bool {
    if scope == observed {
        return true;
    }
    match observed {
        ScopeSelector::Instance { instance_id } => instances.iter().any(|instance| {
            instance.instance_id == *instance_id && scope_matches_instance(scope, instance)
        }),
        ScopeSelector::Server { server_id } => {
            matches!(scope, ScopeSelector::Game { .. })
                && instances.iter().any(|instance| {
                    instance.server_id == *server_id && scope_matches_instance(scope, instance)
                })
        }
        ScopeSelector::Game { .. } => false,
    }
}

/// Workflow #522 BOOK-B4a-1 (the coordinator's rulings of 12-26, ruling 6): when a timeline reset of
/// `catalog` last cleared the fact `key` of the instance `instance`, at or before `time`: the latest
/// occurrence of the events that cover the instance and invalidate the key; `None` when none has
/// occurred. A record of the key in the instance's scope observed at or before that instant is gone
/// from an evaluation at `time`, by the same rule ([`survives_resets`]).
pub fn latest_fact_reset(
    catalog: &CompiledCatalog,
    instance: &InstanceSnapshot,
    key: &str,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Option<u64>> {
    let scope = ScopeSelector::Instance {
        instance_id: instance.instance_id.clone(),
    };
    let mut latest: Option<u64> = None;
    for event in &catalog.catalog().timeline.events {
        if event.invalidates_key(key)
            && scope_covers(&event.scope, &scope, std::slice::from_ref(instance))
        {
            latest = latest.max(invalidation_occurrences(event, time)?.0);
        }
    }
    Ok(latest)
}

/// Evaluates one pinned snapshot without reading clocks, storage, devices, or process state.
pub fn evaluate(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
) -> PolicyEvaluationResult<PolicyEvaluation> {
    evaluate_with_eligibility(catalog, facts, resources, time, seed, |_| {
        Ok(CandidateEligibility::Eligible)
    })
}

/// #455 P2 (register §1.505): [`evaluate`] with the readings the host gave the pools read from
/// rows of a list, inside `left_out` ([`LeftOutFacts::give_pool_readings`]); what the forward
/// projection evaluates each of its steps with. With nothing left out it is [`evaluate`].
pub(crate) fn evaluate_with_given_readings(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    left_out: &LeftOutFacts,
) -> PolicyEvaluationResult<PolicyEvaluation> {
    evaluate_scheduling(
        catalog,
        facts,
        resources,
        time,
        seed,
        &BTreeSet::new(),
        None,
        None,
        None,
        &RunSlots::default(),
        &OwedReruns::default(),
        &InstanceHolds::default(),
        &NoProgressGuards::default(),
        &mut CappedMemory::default(),
        &InstancePoolLines::default(),
        left_out,
        &DeviceGroups::default(),
        &mut crate::EvaluatedNeeds::default(),
        |_| Ok(CandidateEligibility::Eligible),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandidateEligibility {
    Eligible,
    /// Workflow #411 B8: eligible, with the runs the Runtime's daily budgets (the task's and its
    /// activity profile's, in the activity day the admission counts) still allow the pair after
    /// this dispatch, as its admission preview counts them. A selected dispatch of a task that
    /// opts in to `dispatch_parameters` carries it as `daily_remaining`; otherwise it is
    /// `Eligible`.
    EligibleWithDailyRemaining {
        daily_remaining: u32,
    },
    Deferred {
        reason: DecisionReason,
        next_wake_unix_ms: Option<u64>,
    },
    /// Workflow #384 D2-S4: the Runtime's deferral of a fact refresh dispatch, with the code of
    /// the gate that deferred it and, when that gate is a limit, which one (D2 model §3.7 row 4);
    /// without a limit the deferral is for now (row 6). The candidate is deferred as under
    /// `Deferred`.
    Refresh {
        reason: DecisionReason,
        next_wake_unix_ms: Option<u64>,
        gate: Code,
        limit: Option<crate::codes::RefreshLimit>,
    },
}

/// Consults the Runtime's read-only admission state before allocating an instance winner.
/// Final admission remains the caller's fenced, locked operation.
pub fn evaluate_with_eligibility<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_immediate_retries(
        catalog,
        facts,
        resources,
        time,
        seed,
        &BTreeSet::new(),
        eligibility,
    )
}

/// `evaluate_with_eligibility` where every (task, instance) pair in `immediate_retries` counts
/// as triggered and passes its task cooldown (Workflow #336 R22): the Runtime names the pairs
/// whose failure is scheduled for a retry within its original admission's window and budget
/// cycle. The eligibility callback still enforces backoff and other admission gates. The
/// feedback stop, placement, budgets and activity windows are unchanged.
pub fn evaluate_with_immediate_retries<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_scheduling(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        None,
        None,
        None,
        &RunSlots::default(),
        &OwedReruns::default(),
        &InstanceHolds::default(),
        &NoProgressGuards::default(),
        &mut CappedMemory::default(),
        &InstancePoolLines::default(),
        &LeftOutFacts::default(),
        &DeviceGroups::default(),
        &mut crate::EvaluatedNeeds::default(),
        eligibility,
    )
}

/// Workflow #384 D2-S4: `evaluate_with_immediate_retries` with the fact refresh (D2 model §3.3,
/// §3.4, §3.7). A candidate that reads an unknown realistic instance fact is deferred under
/// one reason per key, and the instance's recognition maintenance package is requested for the
/// keys its marks write: a dispatch intent of the reserved task [`FACT_REFRESH_TASK_ID`] that
/// competes with the instance's other candidates. Without these inputs (the other entry
/// points) such a candidate is only deferred, `fact_refresh_unbound` without a reader problem.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_fact_refresh<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_scheduling(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        Some(fact_refresh),
        None,
        None,
        &RunSlots::default(),
        &OwedReruns::default(),
        &InstanceHolds::default(),
        &NoProgressGuards::default(),
        &mut CappedMemory::default(),
        &InstancePoolLines::default(),
        &LeftOutFacts::default(),
        &DeviceGroups::default(),
        &mut crate::EvaluatedNeeds::default(),
        eligibility,
    )
}

/// Workflow #411 B15 R2 (`contracts/remedies.md` sections 4, 5 and 6): `evaluate_with_fact_refresh`
/// with the plan of [`crate::plan_remedies`]. A pair the plan requests or retries is treated as
/// triggered and past its cooldown, as an immediate rerun is, ranks among the promoted
/// candidates and carries the plan's reasons; a selected dispatch of a pair with run parameters
/// carries `policy_dispatch_parameters`; a pair the plan defers is deferred with the plan's reason
/// when the eligibility callback answered `Eligible` (the host places it at position 8a itself).
/// Once the allocation is known, a requesting layer's hold names its provider's gate, and a layer
/// whose every provider met a persistent gate stops its round's root. Placement, the feedback
/// stop, budgets, the host budget and one winner per instance are unchanged; between several
/// requested providers the existing ranking decides. With an empty plan the evaluation is the
/// one `evaluate_with_fact_refresh` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_remedies<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_scheduling(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        Some(fact_refresh),
        Some(remedies),
        None,
        &RunSlots::default(),
        &OwedReruns::default(),
        &InstanceHolds::default(),
        &NoProgressGuards::default(),
        &mut CappedMemory::default(),
        &InstancePoolLines::default(),
        &LeftOutFacts::default(),
        &DeviceGroups::default(),
        &mut crate::EvaluatedNeeds::default(),
        eligibility,
    )
}

/// Workflow #411 B41: `evaluate_with_remedies` with the chain handover (module
/// `chain_handover`). On an instance resting on the page a chain's predecessor run ended on, the
/// successor that is a candidate of the round and whose package entry holds that page goes
/// first: the candidates that ranked ahead of it wait under `policy_chain_handover_waiting`
/// while it is dispatched, and take their turn when it is not. `entry_holds` is the Runtime's
/// answer whether a task's package entry holds a page (task, instance alias, page id); it is
/// asked only for a candidate that follows its predecessor on the instance's resting page. With
/// no resting page every evaluation is the one `evaluate_with_remedies` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_chain_handovers<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_run_slots(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        &RunSlots::default(),
        entry_holds,
        eligibility,
    )
}

/// Workflow #427-B (`contracts/scheduling/README.md`, "Shared run limits"):
/// `evaluate_with_chain_handovers` with the policy dispatches admitted or running and the
/// optional `performance.pacing.max_concurrent_runs`. The round deducts no CPU, GPU or IO for a
/// chosen dispatch: a task whose own load exceeds its host's capacity is blocked at placement
/// (`host_capacity_insufficient`), and the only limits the instances share are the heavy-scene
/// slots of a host (`heavy_scene_budget_deferred`, `heavy_scene_budget_exhausted`) and the
/// maximum of concurrent runs (`policy_concurrent_runs_deferred`). Each counts the dispatches
/// admitted or running plus those chosen earlier in the round, each dispatch once, and its
/// reason says both numbers and the limit. With [`RunSlots::default`] the evaluation is the one
/// `evaluate_with_chain_handovers` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_run_slots<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_owed_reruns(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        &OwedReruns::default(),
        entry_holds,
        eligibility,
    )
}

/// Workflow #386 SR-2b-2 (`contracts/policy-suspension.md`, "The rerun"; module `rerun`):
/// `evaluate_with_run_slots` with the owed reruns the Runtime lets in. An owed pair is treated
/// as triggered and past its task cooldown, as an immediate rerun is, and carries the Runtime's
/// reason (`policy_rerun_owed`); one that `promote`s ranks among the promoted candidates, ahead
/// of the instance's other candidates. Feedback stop, placement, budgets, the shared run limits
/// and one winner per instance are unchanged. With no owed rerun the evaluation is the one
/// `evaluate_with_run_slots` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_owed_reruns<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_instance_holds(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        &InstanceHolds::default(),
        entry_holds,
        eligibility,
    )
}

/// UPD-1 fix round 3 (`contracts/scheduling-blackout.md`, "Order of the deferrals", position
/// 4a): `evaluate_with_owed_reruns` with the instances the Runtime holds whole ([`InstanceHolds`]).
/// A candidate of a held instance that is no exempt task and that the round settles before it
/// asks the eligibility callback (behind its instance's selected candidate, behind the shared run
/// limits, held by a chain handover) is deferred with the hold's reason and no wake instead of
/// that settlement's own reason; a fact refresh's names the hold's gate. Every candidate the
/// callback is asked about is answered by the callback, as before, so the order of the deferrals
/// is unchanged. With no hold the evaluation is the one `evaluate_with_owed_reruns` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_instance_holds<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_no_progress(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        instance_holds,
        &NoProgressGuards::default(),
        entry_holds,
        eligibility,
    )
}

/// SS-4 (register §1.231; `contracts/scheduling/README.md`, "No-progress guard"):
/// `evaluate_with_instance_holds` with the no-progress guards the Runtime armed
/// ([`NoProgressGuards`], kept by its [`NoProgressMemory`]). A pair whose trigger is true, whose
/// feedback stop did not fire and whose cooldown has passed, whose latest run is its guard's
/// dispatch and succeeded, and none of whose basis keys reads a value other than at that
/// dispatch's admission, is deferred with `policy_no_progress` and no wake before it is placed: it
/// is not a candidate, so neither the net-benefit gate nor the Runtime's gates see it. An
/// immediate rerun, a remedy request or retry and an owed rerun are never held, as they are past
/// the cooldown. With no guard the evaluation is the one `evaluate_with_instance_holds` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_no_progress<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_capped_spending(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        &mut CappedMemory::default(),
        entry_holds,
        eligibility,
    )
}

/// SS-2h (register §1.289; `contracts/scheduling/README.md`, "Pool lines", "Capped spending
/// order"): `evaluate_with_no_progress` with the Runtime's memory of the capped episodes
/// ([`CappedMemory`]), which the evaluation reads and updates. A pool whose reading reaches its
/// cap enters a capped episode on its instance; each round freezes the pool's consumers that can
/// be dispatched by their value per unit consumed and spends the pool down to its stop line, one
/// dispatch at a time, never below its hard line; below the cap a judged candidate never leaves a
/// pool below its hard line. Every other entry point evaluates with an empty memory. SCHED-C1d
/// (register §1.299): the Runtime keeps the memory across a start ([`CappedMemory::kept`],
/// [`CappedMemory::restore`]). A catalog without a valued pool evaluates as
/// `evaluate_with_no_progress` does, byte for byte. SCHED-C1e: no instance sets lines here
/// ([`evaluate_with_instance_lines`] with none).
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_capped_spending<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_instance_lines(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        &InstancePoolLines::default(),
        entry_holds,
        eligibility,
    )
}

/// SCHED-C1e (register §1.299 SC1-12; `contracts/scheduling/README.md`, "Lines for one
/// instance"): `evaluate_with_capped_spending` with the lines each instance's
/// `scheduling.pool_lines` gives its pools ([`InstancePoolLines`]), which the Runtime reads from
/// the configuration in effect at every evaluated cycle. For a pool an instance's set names, on
/// that instance, the set replaces the catalog's lines whole; every other pool and instance keeps
/// the catalog's lines, or the defaults. With no set the evaluation is the one
/// `evaluate_with_capped_spending` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_instance_lines<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    instance_lines: &InstancePoolLines,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_left_out_facts(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        instance_lines,
        &LeftOutFacts::default(),
        entry_holds,
        eligibility,
    )
}

/// Workflow #428 S168-LB1a (since 0.12.55; `contracts/instance-fact-store.md`, "Left out of the
/// projection"): `evaluate_with_instance_lines` with the instance facts the Runtime's projection
/// left out of `facts` for their record list's rows ([`LeftOutFacts`]). A predicate, a pool or a
/// document that reads such a key on its instance reads it as missing, as before, but the key
/// raises no fact refresh demand there: the candidate keeps the reason its unknown read gives
/// (`trigger_unknown`, `feedback_stop_unknown`, `selection_input_unknown`), with no
/// `fact_refresh_*` reason, and the instance's reader is not asked for it. With nothing left out
/// the evaluation is the one `evaluate_with_instance_lines` gives.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_left_out_facts<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    instance_lines: &InstancePoolLines,
    left_out: &LeftOutFacts,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_device_groups(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        instance_lines,
        left_out,
        &DeviceGroups::default(),
        entry_holds,
        eligibility,
    )
}

/// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One pick per device per round"):
/// `evaluate_with_left_out_facts` with the device each instance runs on ([`DeviceGroups`]). A
/// round selects at most one candidate per device: the device's first candidate in the
/// allocation order wins it, and every later candidate of another member of the device waits
/// with `device_group_waiting` (`device_group_wait` `selected`, `alias` the winning member,
/// `task_id` its task), with exactly the state, the eligibility and the wake (none of its own)
/// of a candidate that waits behind its own instance's winner with `instance_already_selected`;
/// a later candidate of the winning member keeps that code. Members rank by today's scores,
/// unchanged. With no device of several members the evaluation is the one
/// `evaluate_with_left_out_facts` gives.
///
/// Workflow #437 ORD-1b (`contracts/scheduling/README.md`, "Order within one device"): with the
/// order inputs ([`DeviceGroups::with_order`]) a device of several selects instead by the order
/// within one device, and its waiting candidates carry the order's values; a device of one never
/// reads them, and without them the evaluation is MAPP-1's above.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_device_groups<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    instance_lines: &InstancePoolLines,
    left_out: &LeftOutFacts,
    device_groups: &DeviceGroups,
    entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    evaluate_with_goal_needs(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        fact_refresh,
        remedies,
        chain_handover,
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        instance_lines,
        left_out,
        device_groups,
        entry_holds,
        eligibility,
    )
    .map(|(evaluation, _)| evaluation)
}

/// #455 RR4b-2 (register §1.562; `contracts/runtime-interface.md`, "The goal page's needs and
/// lines"): `evaluate_with_device_groups` with what it gave of the needs of the instances' stored
/// records ([`crate::EvaluatedNeeds`]): for each instance whose set it stacked, the set and the
/// numbers of each goal's `goal_records_need` with the tasks whose term carried it, as the
/// resolution of the instance's goals computed them for its decisions. The evaluation is the one
/// `evaluate_with_device_groups` gives, byte for byte; nothing more is computed for what is handed
/// out, which the host keeps for the goal page's parts `needs` and `items`. Fix round 1: and the
/// lines in effect its benefit gate judged by, on which the host notes the tasks the standing
/// decisions say were pressed (`EvaluatedNeeds::note_pressed`), for the part `lines`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_goal_needs<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    fact_refresh: &FactRefreshInputs,
    remedies: &RemedyPlan,
    chain_handover: &ChainHandoverInputs,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    instance_lines: &InstancePoolLines,
    left_out: &LeftOutFacts,
    device_groups: &DeviceGroups,
    mut entry_holds: impl FnMut(&TaskSpec, &str, &str) -> Result<bool, E>,
    eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<(PolicyEvaluation, crate::EvaluatedNeeds), E> {
    let entry_holds: &mut ChainEntryHolds<'_, E> = &mut entry_holds;
    let mut taken = crate::EvaluatedNeeds::default();
    let evaluation = evaluate_scheduling(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        Some(fact_refresh),
        Some(remedies),
        Some((chain_handover, entry_holds)),
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        instance_lines,
        left_out,
        device_groups,
        &mut taken,
        eligibility,
    )?;
    Ok((evaluation, taken))
}

/// #455 RR3e ruling 2 (register §1.560; `contracts/scheduling/README.md`, "The list's reader"):
/// what one judgement of a round gives: its evaluation, or the readings it found owed, with which
/// the round is judged again.
enum Round {
    Evaluated(PolicyEvaluation),
    Owed(OwedListReadings),
}

/// The evaluation every entry point gives ([`evaluate_round`]). #455 RR3e ruling 2 (register
/// §1.560; `contracts/scheduling/README.md`, "The list's reader"): while a list the host gave
/// readings of is bound to its reader, the round is judged first as before; where that judgement
/// finds a candidate held by a pool read from rows of the list that the runs left unread, and the
/// list's reader owed its reading in the pool's unread episode ([`list_reading::owed`]), the round
/// is judged again from the same inputs with that reader treated as triggered, and the first
/// judgement is dropped with the capped episodes it changed. Otherwise the first judgement is the
/// evaluation, byte for byte as without the binding; without a bound list there is one judgement.
/// Fix round 1 (rulings 3 and 6): the round is judged again only for a reader the override can
/// change the dispatch of (one whose trigger is undecided or false, and that its own cooldown does
/// not hold); and the no-progress guards' released pairs are restored with the capped episodes,
/// so nothing of the first judgement is seen after the second. #455 RR4b-2 (register §1.562):
/// `taken` holds what the judgement that is the evaluation gave of the needs (the second one's,
/// when the round is judged again).
#[allow(clippy::too_many_arguments)]
fn evaluate_scheduling<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    refresh_inputs: Option<&FactRefreshInputs>,
    remedies: Option<&RemedyPlan>,
    mut chain: Option<(&ChainHandoverInputs, &mut ChainEntryHolds<'_, E>)>,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    instance_lines: &InstancePoolLines,
    left_out: &LeftOutFacts,
    device_groups: &DeviceGroups,
    taken: &mut crate::EvaluatedNeeds,
    mut eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<PolicyEvaluation, E> {
    let probing = left_out.pool_readings().has_readers();
    let kept = probing.then(|| (capped.clone(), no_progress.released_pairs()));
    let first = evaluate_round(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        refresh_inputs,
        remedies,
        chain
            .as_mut()
            .map(|(inputs, holds)| (*inputs, &mut **holds)),
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        instance_lines,
        left_out,
        device_groups,
        &OwedListReadings::default(),
        probing,
        taken,
        &mut eligibility,
    )?;
    let owed = match first {
        Round::Evaluated(evaluation) => return Ok(evaluation),
        Round::Owed(owed) => owed,
    };
    // Fix round 1 (ruling 6, review F8): the second judgement starts from what the first found.
    if let Some((kept_capped, kept_released)) = kept {
        *capped = kept_capped;
        no_progress.restore_released(kept_released);
    }
    // #455 RR4b-2: nothing of the first judgement is handed out either.
    *taken = crate::EvaluatedNeeds::default();
    match evaluate_round(
        catalog,
        facts,
        resources,
        time,
        seed,
        immediate_retries,
        refresh_inputs,
        remedies,
        chain,
        run_slots,
        owed_reruns,
        instance_holds,
        no_progress,
        capped,
        instance_lines,
        left_out,
        device_groups,
        &owed,
        false,
        taken,
        eligibility,
    )? {
        Round::Evaluated(evaluation) => Ok(evaluation),
        Round::Owed(_) => Err(E::from(PolicyEvaluationError::invalid(
            "a round judged with its owed list readings asked for a judgement again",
        ))),
    }
}

/// One judgement of a round. #455 RR3e ruling 2 (register §1.560): each pair of `owed_readings`
/// is treated as triggered, with its reason (`list_reading_owed`); with `probing`, the judgement
/// stops before the fact refresh and the allocation when it finds a reading owed, and gives it.
/// Fix round 1 (ruling 3): a reading owed to a pair the override changes nothing for is no stop;
/// the pair's decision carries the reason, in either judgement, at the same place.
#[allow(clippy::too_many_arguments)]
fn evaluate_round<E: From<PolicyEvaluationError>>(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
    seed: u64,
    immediate_retries: &BTreeSet<(String, String)>,
    refresh_inputs: Option<&FactRefreshInputs>,
    remedies: Option<&RemedyPlan>,
    chain: Option<(&ChainHandoverInputs, &mut ChainEntryHolds<'_, E>)>,
    run_slots: &RunSlots,
    owed_reruns: &OwedReruns,
    instance_holds: &InstanceHolds,
    no_progress: &NoProgressGuards,
    capped: &mut CappedMemory,
    instance_lines: &InstancePoolLines,
    left_out: &LeftOutFacts,
    device_groups: &DeviceGroups,
    owed_readings: &OwedListReadings,
    probing: bool,
    taken: &mut crate::EvaluatedNeeds,
    mut eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
) -> Result<Round, E> {
    validate_inputs(catalog, facts, resources, time)?;
    validate_run_slots(run_slots)?;
    // Stored resource target policies are read before the time-validity projection, so a
    // timeline reset never silently withdraws one (Workflow #308 RT-S1b). Workflow #455 RR3
    // (register §1.538, ruling 5): the needs the host computed from each instance's stored
    // records are stacked on them, in memory, for this evaluation alone. #455 SL2 (register
    // §1.547): each record is read without its lines, which weigh nothing, before the needs are
    // stacked. #455 SL3 (register §1.559): the lines in effect, read from the same records, go to
    // the benefit gate through the placement context.
    let (weighed, stored_lines) =
        crate::resource_targets::weighed_policies_and_lines(catalog, facts, time)?;
    // #455 RR4b-2 fix round 1 (register §1.562): the lines in effect it judges by are handed out
    // too, for the host to note the tasks they pressed once the decisions stand.
    taken.give_lines(&stored_lines);
    let target_policies = crate::resource_targets::stack_record_needs(
        weighed,
        left_out.record_needs(),
        &facts.instances,
    );
    // Workflow #411 P19: each task's own last result, as the input holds it: no timeline reset
    // clears it. A task's own edges read it (`evaluate_predicate`'s `task_state`).
    let last_results: BTreeMap<(&str, &str), &TaskRuntimeSnapshot> = facts
        .tasks
        .iter()
        .map(|state| ((state.task_id.as_str(), state.instance_id.as_str()), state))
        .collect();

    // Workflow #522 BOOK-B4b-3: each pair's latest dispatch as the input holds it, by which a chain's
    // steps are known to have gone by: a timeline reset takes no run back.
    let latest_runs = facts.tasks.as_slice();
    let mut effective_facts = project_time_validity(catalog, facts, time)?;
    // #455 P2 (register §1.505): the readings the host gave the pools read from rows of a list,
    // as the same resets leave them.
    let given = project_given_validity(catalog, left_out.pool_readings(), &facts.instances, time)?;
    // #486 ASLEEP-1 (register §1.497): an asleep instance is judged as if it were available
    // (placement, the order of the deferrals, the benefit gate, the pool lines, the no-progress
    // guard, the ranking, its fact refresh's own gates); the round selects nothing on it below.
    let asleep = instance_holds.judge_asleep_as_available(&mut effective_facts.instances);
    let facts = &effective_facts;

    let catalog_bundle = catalog.catalog();
    let task_states: BTreeMap<(&str, &str), &TaskRuntimeSnapshot> = facts
        .tasks
        .iter()
        .map(|state| ((state.task_id.as_str(), state.instance_id.as_str()), state))
        .collect();
    let pool_specs: BTreeMap<&str, &PoolSpec> = catalog_bundle
        .pools
        .pools
        .iter()
        .map(|pool| (pool.id.as_str(), pool))
        .collect();
    // #477 LF-1 (register §1.509): a pool whose reading misses a run that was handed a `run_cap`
    // is unknown for every reader of the evaluation. #455 RR3c (register §1.543): so is one the
    // production told under a goal's gap since its reading has reached that gap (#455 RR3d,
    // register §1.548: summed over the dispatches since the reading), a resource target's
    // observation of it included (`PoolValues::produced`).
    let pool_values = evaluation_pool_values(&pool_specs, resources, facts, &given, time)
        .without_unshown(
            &pool_specs,
            facts,
            (&catalog_bundle.tasks.tasks, latest_runs),
            &left_out.handed_runs,
            time,
        );
    // #428 SCHED-C1f1 (register §1.303 SC1F-2): every consumption read from a fact, resolved once
    // from the facts this evaluation pins, for each task and instance its scope covers; every
    // reader of a consumption reads these amounts.
    let amounts = consumption::resolve(&catalog_bundle.tasks.tasks, &pool_specs, facts, time)?;
    // Workflow #522 BOOK-B4a-2: which reading the spending gates take of each pool whose key has a
    // row in force, from the consumption not shown yet by each.
    let pool_values = pool_values.with_spending(
        &pool_specs,
        &catalog_bundle.tasks.tasks,
        &facts.tasks,
        &amounts,
        time,
    )?;
    // Workflow #427-B: each host as the round starts. The round deducts nothing from it; the
    // heavy dispatches chosen in the round are counted beside it (`RoundSlots`).
    let host_resources: BTreeMap<&str, HostView> = resources
        .hosts
        .iter()
        .map(|host| (host.host_id.as_str(), HostView::new(host, run_slots)))
        .collect();

    // #386 CF-5: a capacity read from its fact wakes the evaluation when that reading expires,
    // as the pool's own reading does. #455 P2 (ruling 9): so does the list a pool read from its
    // rows was computed from, at the expiry the host gave.
    let pool_fresh_until = catalog_bundle
        .pools
        .pools
        .iter()
        .flat_map(|pool| {
            [
                pool_record_times(pool, facts, &given).and_then(|(_, expiry)| expiry),
                pool_bound(pool, facts, time)
                    .ok()
                    .and_then(PoolBound::fresh_until),
            ]
        })
        .flatten()
        .filter(|expiry| *expiry >= time.unix_ms)
        .min();
    let mut next_wake = pool_fresh_until.and_then(|expiry| expiry.checked_add(1));
    let timeline_events: BTreeMap<&str, &TimelineEvent> = catalog_bundle
        .timeline
        .events
        .iter()
        .map(|event| (event.id.as_str(), event))
        .collect();
    let mut invalidation_wake = None;
    for event in &catalog_bundle.timeline.events {
        let wake = if event.validity.is_some() {
            timeline_window(event, time)?.next_wake
        } else {
            next_schedule_occurrence(&event.schedule, time)?
        };
        next_wake = min_wake(next_wake, wake);
        if !event.invalidates_fact_prefixes.is_empty() {
            invalidation_wake =
                min_wake(invalidation_wake, invalidation_occurrences(event, time)?.1);
        }
    }
    next_wake = min_wake(next_wake, invalidation_wake);
    // Admission's existing freshness ceiling is inclusive; V2 boundaries are exclusive.
    let timeline_fresh_until =
        if catalog_bundle.timeline.schema_version == crate::SCHEDULING_SCHEMA_VERSION_V2 {
            next_wake
                .map(|boundary| {
                    boundary.checked_sub(1).ok_or_else(|| {
                        PolicyEvaluationError::overflow(
                            "timeline boundary has no preceding Unix millisecond",
                        )
                    })
                })
                .transpose()?
        } else {
            invalidation_wake.and_then(|boundary| boundary.checked_sub(1))
        };
    // SCHED-C1f1 (ruling 1): a usable consumption record wakes the evaluation a millisecond after
    // it lapses, as a pool's reading does, and the evaluation then reads the fallback; it bounds
    // the freshness of the candidates that read it only (`ConsumptionAmounts::fresh_until`).
    next_wake = min_wake(next_wake, amounts.next_wake()?);
    let mut preload_hint = None;
    // SS-2: each task by id with its position in the catalog (its declared order).
    let declared_tasks: BTreeMap<&str, (usize, &TaskSpec)> = catalog_bundle
        .tasks
        .tasks
        .iter()
        .enumerate()
        .map(|(index, task)| (task.id.as_str(), (index, task)))
        .collect();
    // SS-2f: each instance's most recent policy dispatch, from the snapshots the round holds.
    let turns = InstanceTurns::new(&facts.tasks);
    let placement_context = PlacementContext {
        profiles: catalog_bundle.activity.profiles.as_slice(),
        pool_specs: &pool_specs,
        pool_values: &pool_values,
        hosts: &host_resources,
        time,
        seed,
        tasks: &declared_tasks,
        task_states: &task_states,
        last_results: &last_results,
        facts,
        timeline_events: &timeline_events,
        turns: &turns,
        instance_lines,
        stored_lines: &stored_lines,
        amounts: &amounts,
        left_out,
        asleep: &asleep,
    };
    let mut work = Vec::new();
    let mut candidates = Vec::new();
    // Workflow #384 D2-S4: the candidates deferred for unknown realistic keys they read.
    let mut affected = Vec::new();
    // #455 RR3e fix round 1 (register §1.560, ruling 3): with `probing`, the pairs whose trigger is
    // true here, the Runtime's own overrides included: an owed reading changes nothing for them but
    // a reason.
    let mut triggered = BTreeSet::new();

    for task in &catalog_bundle.tasks.tasks {
        let referenced_outcome_keys = catalog.referenced_outcome_keys(&task.id);
        let matching_instances: Vec<&InstanceSnapshot> = facts
            .instances
            .iter()
            .filter(|instance| scope_matches_instance(&task.scope, instance))
            .collect();
        if matching_instances.is_empty() {
            work.push(TaskWork::blocked_without_instance(
                task.id.clone(),
                reason(
                    PolicyCode::ScopeWithoutInstance,
                    "no runtime instance matches the task scope",
                ),
            ));
            continue;
        }

        for instance in matching_instances {
            let state = task_states
                .get(&(task.id.as_str(), instance.instance_id.as_str()))
                .copied();
            let last_result = last_results
                .get(&(task.id.as_str(), instance.instance_id.as_str()))
                .copied();
            let decision_scope = ScopeSelector::Instance {
                instance_id: instance.instance_id.clone(),
            };
            // The coordinator's ruling of 12-20: the window a `once_per_window` of the task reads,
            // read only for a task that writes one, so that every other task evaluates as before.
            let own_window = if names_once_per_window(task) {
                current_activity_window(&catalog_bundle.activity.profiles, instance, time)?
            } else {
                None
            };
            let own = OwnWindow {
                window: own_window.as_ref(),
                state,
            };
            let mut task_work = TaskWork::new(task.id.clone(), instance.instance_id.clone());
            // SCHED-C1f1 (SC1F-4): a consumption record that is present and current but not
            // usable is the first reason of every decision of the task on the instance.
            task_work
                .reasons
                .extend(amounts.warnings(&task.id, &instance.instance_id));
            let mut trigger = evaluate_predicate(
                &task.trigger,
                last_result,
                own,
                &decision_scope,
                facts,
                &pool_specs,
                &pool_values,
                time,
                &timeline_events,
                &mut task_work.reasons,
            )?;
            // Workflow #336 R22: a failed task whose failure carries a failure identity (a
            // linear task's, and since Workflow #390 EXEC-3 a page-graph task's) reruns at once,
            // without waiting for its trigger or its cooldown.
            let immediate_retry = immediate_retries.iter().any(|(task_id, instance_id)| {
                *task_id == task.id && *instance_id == instance.instance_id
            });
            if immediate_retry {
                trigger.truth = PredicateTruth::True;
                trigger.suggestions.clear();
                task_work.reasons.push(reason(
                    PolicyCode::FailureRetryImmediate,
                    "the latest failure is rerun at once: its trigger and cooldown are not awaited",
                ));
            }
            // Workflow #411 B15 R2: a remedy request or retry is treated as triggered and past
            // its cooldown too, with the plan's reasons.
            let remedy_override =
                remedies.and_then(|plan| plan.trigger_override(&task.id, &instance.instance_id));
            if let Some(remedy_override) = remedy_override {
                trigger.truth = PredicateTruth::True;
                trigger.suggestions.clear();
                task_work
                    .reasons
                    .extend(remedy_override.reasons().iter().cloned());
            }
            // Workflow #386 SR-2b-2: an owed rerun is treated as triggered and past its cooldown
            // too, with the Runtime's reason (`policy_rerun_owed`).
            let owed_rerun = owed_reruns.get(&task.id, &instance.instance_id);
            if let Some(owed_rerun) = owed_rerun {
                trigger.truth = PredicateTruth::True;
                trigger.suggestions.clear();
                task_work.reasons.push(owed_rerun.reason.clone());
            }
            if probing && matches!(trigger.truth, PredicateTruth::True) {
                triggered.insert((task.id.clone(), instance.instance_id.clone()));
            }
            // #455 RR3e ruling 2 (register §1.560): the reader of a list owed its reading is
            // treated as triggered too, with the Runtime's reason (`list_reading_owed`), but not
            // past its cooldown, nor exempt from the no-progress guard: every later gate holds it
            // as it holds any candidate.
            if let Some(owed_reading) = owed_readings.get(&task.id, &instance.instance_id) {
                trigger.truth = PredicateTruth::True;
                trigger.suggestions.clear();
                task_work.reasons.push(owed_reading.clone());
            }
            task_work.next_wake_unix_ms = trigger.next_wake_unix_ms;
            task_work.chance_end_unix_ms = trigger.end_unix_ms;
            if let Some(not_before_unix_ms) = trigger.next_wake_unix_ms {
                consider_preload_hint(
                    &mut preload_hint,
                    PreloadHint {
                        task_id: task.id.clone(),
                        package_ref: task.procedure_ref.clone(),
                        confidence_milli: if trigger.suggestions.is_empty() {
                            750
                        } else {
                            250
                        },
                        not_before_unix_ms,
                    },
                );
            }

            match trigger.truth {
                PredicateTruth::False => {
                    task_work.eligibility = EligibilityState::False;
                    task_work.state = SchedulingDecisionState::Blocked;
                    task_work.reasons.push(with_book_keys(
                        reason(
                            PolicyCode::TriggerFalse,
                            "the task trigger evaluated to false for this instance",
                        ),
                        &trigger.book_keys,
                    ));
                }
                PredicateTruth::Unknown => {
                    if refresh_inputs.is_some() {
                        affected.extend(predicate_refresh(
                            work.len(),
                            task,
                            state,
                            instance,
                            &placement_context,
                            facts,
                            &trigger.suggestions,
                        )?);
                    }
                    task_work.suggestions = trigger.suggestions;
                    task_work.reasons.push(reason(
                        PolicyCode::TriggerUnknown,
                        "the task trigger requires additional observations",
                    ));
                }
                PredicateTruth::True => {
                    let window =
                        current_activity_window(&catalog_bundle.activity.profiles, instance, time)?;
                    let has_window_result = window.as_ref().is_some_and(|window| {
                        if referenced_outcome_keys.is_empty() {
                            settled_in_window(state, window).is_some()
                        } else {
                            facts.outcomes.iter().any(|outcome| {
                                outcome.task_id == task.id
                                    && referenced_outcome_keys.contains(&outcome.outcome_key)
                                    && outcome.instance_id == instance.instance_id
                                    && outcome.activity_window_id.as_deref()
                                        == Some(window.window_id.as_str())
                                    && window.contains(outcome.observed_at_unix_ms)
                                    && outcome
                                        .expires_at_unix_ms
                                        .is_none_or(|expiry| time.unix_ms <= expiry)
                            })
                        }
                    });
                    let mut stop = if has_window_result {
                        evaluate_predicate(
                            &task.feedback_stop,
                            last_result,
                            own,
                            &decision_scope,
                            facts,
                            &pool_specs,
                            &pool_values,
                            time,
                            &timeline_events,
                            &mut task_work.reasons,
                        )?
                    } else {
                        PredicateEvaluation::known(false, None)
                    };
                    if has_window_result {
                        let result_expiry = facts
                            .outcomes
                            .iter()
                            .filter(|outcome| {
                                outcome.task_id == task.id
                                    && outcome.instance_id == instance.instance_id
                                    && referenced_outcome_keys.contains(&outcome.outcome_key)
                                    && window.as_ref().is_some_and(|window| {
                                        outcome.activity_window_id.as_deref()
                                            == Some(window.window_id.as_str())
                                            && window.contains(outcome.observed_at_unix_ms)
                                    })
                                    && outcome
                                        .expires_at_unix_ms
                                        .is_none_or(|expiry| expiry >= time.unix_ms)
                            })
                            .filter_map(|outcome| outcome.expires_at_unix_ms)
                            .min();
                        stop.fresh_until_unix_ms =
                            min_wake(stop.fresh_until_unix_ms, result_expiry);
                        stop.wake_at(result_expiry.and_then(|expiry| expiry.checked_add(1)));
                    }
                    if let Some(window) = window.filter(|_| has_window_result) {
                        stop.wake_at(Some(window.until_unix_ms));
                        stop.fresh_until_unix_ms = min_wake(
                            stop.fresh_until_unix_ms,
                            window.until_unix_ms.checked_sub(1),
                        );
                    }
                    task_work.next_wake_unix_ms =
                        min_wake(task_work.next_wake_unix_ms, stop.next_wake_unix_ms);
                    task_work.chance_end_unix_ms =
                        min_wake(task_work.chance_end_unix_ms, stop.end_unix_ms);
                    match stop.truth {
                        PredicateTruth::True => {
                            task_work.eligibility = EligibilityState::False;
                            task_work.state = SchedulingDecisionState::Blocked;
                            task_work.reasons.push(with_book_keys(
                                reason(
                                    PolicyCode::FeedbackStopTrue,
                                    "the feedback stop predicate evaluated to true for this instance",
                                ),
                                trigger.book_keys.iter().chain(&stop.book_keys),
                            ));
                        }
                        PredicateTruth::Unknown => {
                            if refresh_inputs.is_some() {
                                affected.extend(predicate_refresh(
                                    work.len(),
                                    task,
                                    state,
                                    instance,
                                    &placement_context,
                                    facts,
                                    &stop.suggestions,
                                )?);
                            }
                            task_work.suggestions = stop.suggestions;
                            task_work.reasons.push(reason(
                                PolicyCode::FeedbackStopUnknown,
                                "the feedback stop predicate requires additional observations",
                            ));
                        }
                        PredicateTruth::False => {
                            task_work.eligibility = EligibilityState::True;
                            task_work.state = SchedulingDecisionState::Eligible;
                            task_work.reasons.push(with_book_keys(
                                reason(
                                    PolicyCode::TaskEligible,
                                    "trigger passed and feedback stop did not fire",
                                ),
                                trigger.book_keys.iter().chain(&stop.book_keys),
                            ));
                            // SCHED-C1f1 (ruling 1): and by every usable consumption record of
                            // the instance a reader of its decision reads.
                            let facts_fresh_until_unix_ms = min_wake(
                                min_wake(
                                    min_wake(trigger.fresh_until_unix_ms, stop.fresh_until_unix_ms),
                                    min_wake(timeline_fresh_until, pool_fresh_until),
                                ),
                                amounts.fresh_until(task, &instance.instance_id),
                            );
                            let cooldown_until = state
                                .filter(|_| {
                                    !immediate_retry
                                        && remedy_override.is_none()
                                        && owed_rerun.is_none()
                                })
                                .and_then(|state| state.last_dispatched_unix_ms)
                                .map(|last| {
                                    last.checked_add(task.cooldown_ms).ok_or_else(|| {
                                        PolicyEvaluationError::overflow(format!(
                                            "task '{}' cooldown overflowed",
                                            task.id
                                        ))
                                    })
                                })
                                .transpose()?;
                            let cooling = cooldown_until.is_some_and(|until| time.unix_ms < until);
                            // SS-4: a pair whose latest successful run made no progress waits for a
                            // reading of another value, past its cooldown and before placement;
                            // the Runtime's own reruns and requests are never held. SS-4b
                            // (register §1.310): only while it is due for the cause its guard
                            // served, its trigger read as it is true now; the evaluation that
                            // would hold it, past the cooldown, releases the guard otherwise.
                            let no_progress_hold = if cooling
                                || immediate_retry
                                || remedy_override.is_some()
                                || owed_rerun.is_some()
                            {
                                None
                            } else {
                                no_progress.hold(
                                    task,
                                    &instance.instance_id,
                                    &NoProgressDecision {
                                        task_state: last_result,
                                        own,
                                        scope: &decision_scope,
                                        facts,
                                        pool_specs: &pool_specs,
                                        pool_values: &pool_values,
                                        time,
                                        timeline_events: &timeline_events,
                                    },
                                    catalog.catalog_hash(),
                                )?
                            };
                            if cooling {
                                task_work.state = SchedulingDecisionState::Deferred;
                                task_work.reasons.push(reason(
                                    PolicyCode::TaskCooldownActive,
                                    "the task-specific dispatch cooldown has not elapsed",
                                ));
                                task_work.next_wake_unix_ms =
                                    min_wake(task_work.next_wake_unix_ms, cooldown_until);
                                // Idle plan first slice (the coordinator's ruling of 12-20): the
                                // cooldown's end itself, for the idle plan alone; the wake above
                                // is unchanged.
                                task_work.cooldown_until_unix_ms = cooldown_until;
                            } else if let Some(held) = no_progress_hold {
                                // No wake: a reading of the basis wakes the scheduler.
                                task_work.state = SchedulingDecisionState::Deferred;
                                task_work.reasons.push(held);
                            } else {
                                match build_candidate(
                                    work.len(),
                                    task,
                                    state,
                                    instance,
                                    &placement_context,
                                    facts_fresh_until_unix_ms,
                                )? {
                                    PlacementResult::Candidate(candidate) => {
                                        task_work.rank = Some(candidate.rank.clone());
                                        task_work.record = Some(RankRecord {
                                            base_total: candidate.rank.total_score,
                                            stage: None,
                                            resources: None,
                                            promoted: false,
                                            affinity: candidate.affinity,
                                            tie_breaker: candidate.tie_breaker,
                                            tie: candidate.tie.clone(),
                                            chain_head: candidate.chain_head.clone(),
                                            benefit: None,
                                        });
                                        candidates.push(*candidate);
                                    }
                                    PlacementResult::Blocked(blocked_reason) => {
                                        task_work.state = SchedulingDecisionState::Blocked;
                                        task_work.reasons.push(blocked_reason);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            normalize_suggestions(&mut task_work.suggestions);
            work.push(task_work);
        }
    }

    // #455 RR3e ruling 2 (register §1.560): the readings the benefit gate's held candidates wait
    // for, by instance and key; fix round 1 (ruling 4): and those the pools' lines and the reserve
    // gate hold.
    let mut list_waits = ListWaits::default();
    let (mut candidates, scored_affected, spends) = apply_priority_selection(
        catalog,
        facts,
        &placement_context,
        candidates,
        &mut work,
        &target_policies,
        refresh_inputs.is_some(),
        &mut *capped,
        &mut list_waits,
        taken,
    )?;
    affected.extend(scored_affected);
    // Workflow #411 B15 R2: a remedy request or retry ranks among the promoted candidates.
    if let Some(plan) = remedies {
        for candidate in &mut candidates {
            if plan
                .trigger_override(&candidate.task_id, &candidate.instance_id)
                .is_some_and(crate::RemedyOverride::promoted)
            {
                candidate.promoted = true;
                if let Some(record) = work[candidate.work_index].record.as_mut() {
                    record.promoted = true;
                }
            }
        }
    }
    // Workflow #386 SR-2b-2: an owed rerun that `promote`s ranks among the promoted candidates,
    // ahead of its instance's other candidates; one that does not keeps its rank.
    for candidate in &mut candidates {
        if owed_reruns
            .get(&candidate.task_id, &candidate.instance_id)
            .is_some_and(|owed_rerun| owed_rerun.promote)
        {
            candidate.promoted = true;
            if let Some(record) = work[candidate.work_index].record.as_mut() {
                record.promoted = true;
            }
        }
    }
    // #455 RR3e ruling 2 (register §1.560): the first judgement of a round in which a list is bound
    // to its reader looks, before the fact refresh and the allocation, for a candidate held by a
    // pool read from rows of the list that the runs left unread, whose reader is owed its reading
    // in the pool's unread episode; with one, the round is judged again (`evaluate_scheduling`).
    // Fix round 1 (ruling 3): only for a reader the override can change the dispatch of; a reading
    // owed to any other is noted on its decision here, in the first judgement or the second.
    if probing {
        let owed = list_reading::owed(
            &list_reading::Probe {
                tasks: &catalog_bundle.tasks.tasks,
                pool_specs: &pool_specs,
                pool_values: &pool_values,
                facts,
                bindings: left_out.pool_readings(),
                handed: &left_out.handed_runs,
                idle_closed: refresh_inputs.map(|inputs| &inputs.idle_closed),
                triggered: &triggered,
                task_states: &task_states,
                now_unix_ms: time.unix_ms,
            },
            &work,
            list_waits,
        );
        if owed.judges_again() {
            return Ok(Round::Owed(owed));
        }
        owed.note(&mut work);
    } else {
        owed_readings.note(&mut work);
    }
    // Workflow #384 D2-S4: every instance's recognition maintenance package joins the allocation
    // for the keys its affected candidates read, unless its own gates hold it back.
    let refresh_plans = match refresh_inputs {
        Some(inputs) => fact_refresh::plan(
            &fact_refresh::PlanContext {
                inputs,
                facts,
                profiles: catalog_bundle.activity.profiles.as_slice(),
                hosts: &host_resources,
                task_states: &task_states,
                time,
                seed,
            },
            affected,
            &mut work,
            &mut candidates,
        )?,
        None => Vec::new(),
    };
    // The gate that kept each planned package from the allocation's dispatch, by work index.
    let mut refresh_gates = BTreeMap::<usize, RefreshGate>::new();

    // SS-2b: the tiers and the net benefit order the round only when the catalog marks a task.
    let tiers = benefit_tiers(catalog);
    // SS-2h: a capped block takes its lead's place, after the promotions.
    capped::assign_leads(&mut candidates);
    candidates.sort_by(|left, right| allocation_order(left, right, tiers, &turns));
    // Workflow #411 B41: on an instance where a chain step hands over on its page, the successor
    // is allocated before the candidates that ranked ahead of it. A deferral under one of
    // `successor_waits` (the Runtime's random delay) is part of the successor's dispatch.
    // Workflow #437 MAPP-1b: the handovers are keyed by device, and the successor goes before
    // the candidates of its device's other members too.
    let successor_waits = chain
        .as_ref()
        .map_or_else(Vec::new, |(inputs, _)| inputs.successor_wait_codes.clone());
    let mut handovers = match chain {
        Some((inputs, entry_holds)) => chain_handover::plan(
            inputs,
            entry_holds,
            &catalog_bundle.tasks.tasks,
            &task_states,
            device_groups,
            &mut candidates,
        )?,
        None => BTreeMap::new(),
    };

    // Workflow #427-B: the dispatches chosen so far in the round against the shared run limits.
    let mut round_slots = RoundSlots::default();
    let mut selected_instances = BTreeSet::new();
    // Workflow #437 MAPP-1: the member and task that won each device this round, by device key.
    let mut selected_devices = BTreeMap::<String, (String, String)>::new();
    // SS-2h: the capped block (pool) and task of each instance's selected candidate, when it is
    // one; a later candidate of the same block waits for it as for its head.
    let mut selected_blocks = BTreeMap::<String, (String, String)>::new();
    let mut dispatch_intents = Vec::new();
    let mut reason_chains = Vec::new();
    // (reason chain index, work index) of every selected candidate, for its decision record.
    let mut selected = Vec::new();
    // #486 ASLEEP-1: the (task, instance) of each candidate the round would have selected on an
    // asleep instance, which its capped block does not pass for its round.
    let mut woken_for = BTreeSet::<(String, String)>::new();

    // Workflow #437 ORD-1b (`contracts/scheduling/README.md`, "Order within one device"): with the
    // order inputs, a device of several selects among its contenders by the order within one
    // device, at its first contender's place in the allocation order, and takes them out of turn;
    // every other candidate takes its turn as before. Without them `ordering` is `None` and the
    // round is the one of before: each candidate in the allocation order.
    let ordering = device_order::DeviceOrdering::new(device_groups, &declared_tasks, time.unix_ms)?;
    let mut queue = candidates.into_iter().map(Some).collect::<Vec<_>>();
    let mut cursor = 0;
    let mut device_round: Option<device_order::DeviceRound> = None;
    let mut ordered_devices = BTreeSet::<String>::new();

    loop {
        // The next pick of the device whose selection runs, if any: `Some(None)` once it ends.
        let mut next = None;
        if let (Some(round), Some(ordering)) = (device_round.as_mut(), ordering.as_ref()) {
            let contenders = device_order::Contenders {
                instance_holds,
                cycle_holds: refresh_inputs.map(|inputs| &inputs.instance_holds),
                handovers: &handovers,
            };
            next = Some(round.next(ordering, &contenders, &queue, &selected_devices));
        }
        let place = match next {
            Some(Some(place)) => place,
            Some(None) => {
                if let (Some(round), Some(ordering)) = (device_round.take(), ordering.as_ref()) {
                    round.finish(
                        ordering,
                        &mut queue,
                        &mut device_order::Rows {
                            work: &mut work,
                            refresh_gates: &mut refresh_gates,
                            selected_devices: &selected_devices,
                            selected_blocks: &selected_blocks,
                            amounts: &amounts,
                        },
                    );
                }
                continue;
            }
            None => match (cursor..queue.len()).find(|place| queue[*place].is_some()) {
                Some(place) => {
                    cursor = place + 1;
                    place
                }
                None => break,
            },
        };
        let Some(candidate) = queue[place].take() else {
            continue;
        };
        // Workflow #437 ORD-1b: the first contender of a device of several starts the device's
        // selection; the next turns go to its picks.
        if device_round.is_none()
            && let Some(ordering) = ordering.as_ref()
            && let Some(device) = ordering.starts(
                &candidate,
                &device_order::Contenders {
                    instance_holds,
                    cycle_holds: refresh_inputs.map(|inputs| &inputs.instance_holds),
                    handovers: &handovers,
                },
                &ordered_devices,
                &selected_devices,
            )
        {
            ordered_devices.insert(device.clone());
            device_round = Some(device_order::DeviceRound::new(device, place));
            queue[place] = Some(candidate);
            continue;
        }
        // Workflow #384 D2-S4: the recognition maintenance package's own deferrals are read by
        // the fact refresh's table (D2 model §3.7 rows 4 and 6).
        let refresh = candidate.task_id == FACT_REFRESH_TASK_ID;
        // UPD-1 fix round 3 (position 4a): the Runtime's hold of the candidate's instance, which
        // each settlement below that comes before the eligibility callback gives way to.
        let instance_hold = instance_holds.held(&candidate.task_id, &candidate.instance_id);
        // Workflow #411 B41: a candidate the instance's chain step goes before waits for it while
        // it is dispatched; the successor counts as not dispatched until it is selected below.
        // Workflow #437 MAPP-1b: the handover of the candidate's device; only the successor's own
        // instance's candidates wait under its reason.
        if let Some(handover) = handovers.get_mut(device_groups.device(&candidate.instance_id)) {
            if handover.holds(candidate.work_index) {
                if let Some(hold) = instance_hold {
                    hold_unasked(
                        hold,
                        refresh,
                        candidate.work_index,
                        &mut work,
                        &mut refresh_gates,
                    );
                    continue;
                }
                let task_work = &mut work[candidate.work_index];
                task_work.state = SchedulingDecisionState::Deferred;
                task_work
                    .reasons
                    .push(handover.waiting_reason(&candidate.instance_id));
                if refresh {
                    refresh_gates.insert(
                        candidate.work_index,
                        RefreshGate::Temporary {
                            gate: Some(PolicyCode::PolicyChainHandoverWaiting.code()),
                            wake: None,
                        },
                    );
                }
                continue;
            }
            if handover.is_successor(candidate.work_index) {
                handover.settle(false);
            }
        }
        if selected_instances.contains(candidate.instance_id.as_str()) {
            // UPD-1 fix round 3: on a held instance only an exempt task can have taken it; every
            // other candidate behind it waits for the hold, not for the winner.
            if let Some(hold) = instance_hold {
                hold_unasked(
                    hold,
                    refresh,
                    candidate.work_index,
                    &mut work,
                    &mut refresh_gates,
                );
                continue;
            }
            settle_behind_instance(
                &candidate,
                None,
                &selected_blocks,
                &amounts,
                &mut work,
                &mut refresh_gates,
            );
            continue;
        }
        // Workflow #437 MAPP-1 (`contracts/device-group.md`, "One pick per device per round"):
        // another member of the candidate's device won the device this round; the candidate
        // waits for it with no wake of its own, as one behind its own instance's winner does.
        if let Some((winner, winner_task)) =
            selected_devices.get(device_groups.device(&candidate.instance_id))
        {
            if let Some(hold) = instance_hold {
                hold_unasked(
                    hold,
                    refresh,
                    candidate.work_index,
                    &mut work,
                    &mut refresh_gates,
                );
                continue;
            }
            work[candidate.work_index]
                .reasons
                .push(device_group_selected_reason(
                    &candidate.instance_id,
                    winner,
                    winner_task,
                ));
            if refresh {
                refresh_gates.insert(
                    candidate.work_index,
                    RefreshGate::Temporary {
                        gate: Some(PolicyCode::DeviceGroupWaiting.code()),
                        wake: None,
                    },
                );
            }
            continue;
        }
        let host = host_resources
            .get(candidate.host_id.as_str())
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "instance '{}' references missing host '{}'",
                    candidate.instance_id, candidate.host_id
                ))
            })?;
        // Workflow #427-B: no CPU, GPU or IO is deducted in the round; only the shared run limits
        // can hold a placed candidate back for the instances' sake.
        if let Some((code, deferral)) =
            round_slots.deferral(run_slots, &candidate.host_id, host, candidate.load)
        {
            if let Some(hold) = instance_hold {
                hold_unasked(
                    hold,
                    refresh,
                    candidate.work_index,
                    &mut work,
                    &mut refresh_gates,
                );
                continue;
            }
            work[candidate.work_index].reasons.push(deferral);
            if refresh {
                refresh_gates.insert(
                    candidate.work_index,
                    RefreshGate::Temporary {
                        gate: Some(code.code()),
                        wake: None,
                    },
                );
            }
            continue;
        }
        let decision_id = deterministic_decision_id(
            catalog.catalog_hash(),
            &candidate.task_id,
            &candidate.instance_id,
            facts.ledger_position,
            &facts.fact_snapshot_id,
            time.unix_ms,
            seed,
        );
        // Workflow #455 G-R2s fix round 3: the void of the instance's targets is part of what
        // the identity covers ([`targets_void_decision_id`]); fix round 4: only on an instance
        // that holds a target record, the one the void changes a decision on (the condition the
        // score stage reads, `apply_priority_selection`), so an instance without a record keeps
        // the identity it has when no game is voided.
        let holds_record = target_policies
            .get(&candidate.instance_id)
            .is_some_and(|recorded| recorded.state.is_some());
        let decision_id = if holds_record && left_out.targets_void(&candidate.instance_id) {
            targets_void_decision_id(&decision_id)
        } else {
            decision_id
        };
        // Workflow #455 RR3 (register §1.538, ruling 6): the needs computed from the instance's
        // stored records are part of what the identity covers ([`record_needs_decision_id`]);
        // an instance without stored records keeps its identity.
        let decision_id = match left_out.record_needs().get(&candidate.instance_id) {
            Some(needs) => record_needs_decision_id(&decision_id, needs.identity()),
            None => decision_id,
        };
        let reason_chain_id = format!("reason:{decision_id}");
        let intent = DispatchIntent {
            decision_id,
            task_id: candidate.task_id.clone(),
            instance_id: candidate.instance_id.clone(),
            operation_id: candidate.operation_id,
            procedure_ref: candidate.procedure_ref,
            procedure_binding_digest: None,
            catalog_hash: catalog.catalog_hash().to_owned(),
            catalog_version: catalog_bundle.tasks.catalog.catalog_version,
            input_ledger_position: facts.ledger_position,
            fact_snapshot_id: facts.fact_snapshot_id.clone(),
            approval_refs: catalog_bundle.tasks.catalog.approval_refs.clone(),
            reason_chain_id,
            expected_duration_ms: candidate.expected_duration_ms,
            yield_points: candidate.yield_points,
            load_profile: candidate.load_profile,
            prerequisites: DispatchPrerequisites {
                fencing_required: true,
                evaluated_at_unix_ms: time.unix_ms,
                facts_fresh_until_unix_ms: candidate.facts_fresh_until_unix_ms,
                activity_profile_id: candidate.activity_profile_id,
                daily_limit: candidate.daily_limit,
                window_iteration_limit: candidate.window_iteration_limit,
                max_runtime_ms: candidate.max_runtime_ms,
                urgency_milli: candidate.rank.urgency_milli,
            },
        };
        let answer = eligibility(&intent)?;
        // Workflow #411 B8: the daily budgets' remaining runs the admission preview counted.
        let daily_remaining = match &answer {
            CandidateEligibility::EligibleWithDailyRemaining { daily_remaining } => {
                Some(*daily_remaining)
            }
            CandidateEligibility::Eligible
            | CandidateEligibility::Deferred { .. }
            | CandidateEligibility::Refresh { .. } => None,
        };
        let (deferral, gate) = match answer {
            // Workflow #411 B15 R2: the plan's hold or stop, at position 8a.
            CandidateEligibility::Eligible
            | CandidateEligibility::EligibleWithDailyRemaining { .. } => match remedies
                .and_then(|plan| plan.deferral(&candidate.task_id, &candidate.instance_id))
            {
                Some(planned) => (
                    Some((planned.reason.clone(), planned.next_wake_unix_ms)),
                    None,
                ),
                None => (None, None),
            },
            CandidateEligibility::Deferred {
                reason,
                next_wake_unix_ms,
            } => (
                Some((reason, next_wake_unix_ms)),
                Some(RefreshGate::Temporary {
                    gate: None,
                    wake: next_wake_unix_ms,
                }),
            ),
            CandidateEligibility::Refresh {
                reason,
                next_wake_unix_ms,
                gate,
                limit,
            } => (
                Some((reason, next_wake_unix_ms)),
                Some(match limit {
                    Some(limit) => RefreshGate::Limit {
                        limit,
                        gate: Some(gate),
                        wake: next_wake_unix_ms,
                    },
                    None => RefreshGate::Temporary {
                        gate: Some(gate),
                        wake: next_wake_unix_ms,
                    },
                }),
            ),
        };
        if let Some((reason, next_wake_unix_ms)) = deferral {
            // Workflow #411 B41: a successor that only waits for its dispatch (its random delay)
            // still goes first; any other deferral lets the candidates it went before run.
            if let Some(handover) = handovers
                .get_mut(device_groups.device(&candidate.instance_id))
                .filter(|handover| handover.is_successor(candidate.work_index))
                && successor_waits.iter().any(|code| reason.outcome.is(*code))
            {
                handover.wait();
            }
            let task_work = &mut work[candidate.work_index];
            task_work.state = SchedulingDecisionState::Deferred;
            task_work.reasons.push(reason);
            task_work.next_wake_unix_ms = next_wake_unix_ms;
            if let Some(gate) = gate.filter(|_| refresh) {
                refresh_gates.insert(candidate.work_index, gate);
            }
            continue;
        }
        // #486 ASLEEP-1 (register §1.497; `contracts/scheduling/README.md`, "An asleep
        // instance"): the candidate the round would select on an asleep instance is the task the
        // instance is woken for. It is not selected: it waits with `instance_asleep_wake_due`, and
        // nothing a dispatch alone causes happens (no intent, no reason chain and no decision
        // record, no shared run slot, no chain step, no capped spend and no pass of its capped
        // block). It takes its instance and its device for the round as a selected candidate does,
        // so every candidate behind it waits as behind one; a fact refresh's names it as its gate,
        // with no wake. #486 ASLEEP-5 (register §1.524, ruling 1): it names no wake of its own
        // either. Until 0.12.83 its wake was the evaluation's time, so the evaluation's own wake was
        // now, and a round whose idle plan did not wake the instance was followed by the next at
        // once, with nothing changed. When the driver looks again for it is the host's to say, from
        // what its idle plan did with it (`PolicyCycle::idle_wake_unix_ms`).
        if asleep.contains(candidate.instance_id.as_str()) {
            let task_work = &mut work[candidate.work_index];
            task_work.state = SchedulingDecisionState::Deferred;
            task_work
                .reasons
                .push(asleep_reason(&candidate.instance_id));
            task_work.next_wake_unix_ms = None;
            if refresh {
                refresh_gates.insert(
                    candidate.work_index,
                    RefreshGate::Temporary {
                        gate: Some(PolicyCode::InstanceAsleepWakeDue.code()),
                        wake: None,
                    },
                );
            }
            if let Some(slot) = &candidate.capped {
                selected_blocks.insert(
                    candidate.instance_id.clone(),
                    (slot.pool_id.clone(), candidate.task_id.clone()),
                );
            }
            selected_devices.insert(
                device_groups.device(&candidate.instance_id).to_owned(),
                (candidate.instance_id.clone(), candidate.task_id.clone()),
            );
            woken_for.insert((candidate.task_id.clone(), candidate.instance_id.clone()));
            selected_instances.insert(candidate.instance_id);
            continue;
        }
        let mut reasons = work[candidate.work_index].reasons.clone();
        // Workflow #411 B15 R2: the read-only parameters the run receives; Workflow #411 B8: a
        // task that opts in adds its schedule values to the same reason, with or without one;
        // #506 S3 (register §1.565): `spend_bounded` among them, from the score stage's answer.
        let remedy_parameters = remedies
            .and_then(|plan| plan.dispatch_parameters(&candidate.task_id, &candidate.instance_id));
        let schedule = catalog_bundle
            .tasks
            .tasks
            .iter()
            .find(|task| task.id == candidate.task_id && task.dispatch_parameters == Some(true))
            .map(|task| {
                dispatch_schedule(
                    task,
                    task_states
                        .get(&(candidate.task_id.as_str(), candidate.instance_id.as_str()))
                        .copied(),
                    catalog_bundle
                        .activity
                        .profiles
                        .iter()
                        .find(|profile| profile.id == intent.prerequisites.activity_profile_id),
                    time,
                    daily_remaining,
                    spends.bounded(candidate.work_index),
                )
            })
            .transpose()?;
        // SS-6: the spend values join the same reason, with no opt-in.
        if let Some(parameters) = dispatch_parameters_reason(
            remedy_parameters,
            schedule,
            spends.values.get(&candidate.work_index),
        ) {
            reasons.push(parameters);
        }
        // SS-2h: the head of a capped pool's order says so.
        if let Some(slot) = &candidate.capped {
            reasons.push(slot.spend.clone());
            selected_blocks.insert(
                candidate.instance_id.clone(),
                (slot.pool_id.clone(), candidate.task_id.clone()),
            );
        }
        reasons.extend([
            reason(
                PolicyCode::PlacementSelected,
                format!(
                    "instance '{}' satisfies scope, capability, affinity, and host budget",
                    candidate.instance_id
                ),
            ),
            reason(
                PolicyCode::RankAssigned,
                format!("deterministic total score {}", candidate.rank.total_score),
            ),
        ]);
        round_slots.choose(&candidate.host_id, candidate.load);
        if let Some(handover) = handovers
            .get_mut(device_groups.device(&candidate.instance_id))
            .filter(|handover| handover.is_successor(candidate.work_index))
        {
            handover.settle(true);
        }
        selected_devices.insert(
            device_groups.device(&candidate.instance_id).to_owned(),
            (candidate.instance_id.clone(), candidate.task_id.clone()),
        );
        selected_instances.insert(candidate.instance_id.clone());
        selected.push((reason_chains.len(), candidate.work_index));
        reason_chains.push(DecisionReasonChain {
            id: intent.reason_chain_id.clone(),
            decision_id: intent.decision_id.clone(),
            reasons: reasons.clone(),
        });
        dispatch_intents.push(intent);
        let task_work = &mut work[candidate.work_index];
        task_work.state = SchedulingDecisionState::Selected;
        task_work.rank = Some(candidate.rank);
        task_work.reasons = reasons;
    }
    // SS-2h fix 1 (b): a capped block's candidate that a gate of its own refused is passed for its
    // round; a whole-instance hold as the cycle starts (the Runtime's positions 1-2 and 4, UPD-1's
    // hold), the Runtime's random delay and a chain step pass none. #486 ASLEEP-1: nor does the
    // candidate an asleep instance is woken for: no gate of its own refused it, and it is not
    // dispatched, so its episode does not advance past it.
    capped::settle(
        capped,
        &work,
        |task_id, instance_id| {
            instance_holds.held(task_id, instance_id).is_some()
                || refresh_inputs
                    .is_some_and(|inputs| inputs.instance_holds.contains_key(instance_id))
                || woken_for.contains(&(task_id.to_owned(), instance_id.to_owned()))
        },
        &successor_waits,
    );
    // Workflow #384 D2-S4: the affected candidates' reasons, before any dispatch decision record
    // lists them.
    if let Some(inputs) = refresh_inputs {
        fact_refresh::finish(
            &refresh_plans,
            &refresh_gates,
            inputs,
            facts,
            time,
            &mut work,
        )?;
    }
    if let Some(plan) = remedies.filter(|plan| plan.has_requests()) {
        finish_remedy_holds(plan, &mut work);
    }
    append_decision_records(&mut work, &mut reason_chains, &selected, &target_policies)?;
    work.sort_by(|left, right| {
        left.task_id.cmp(&right.task_id).then_with(|| {
            left.instance_id
                .as_deref()
                .cmp(&right.instance_id.as_deref())
        })
    });

    for task_work in &work {
        next_wake = min_wake(next_wake, task_work.next_wake_unix_ms);
    }
    Ok(Round::Evaluated(PolicyEvaluation {
        decisions: work.into_iter().map(TaskDecision::from).collect(),
        next_wake_unix_ms: next_wake,
        preload_hint,
        dispatch_intents,
        reason_chains,
    }))
}

#[derive(Debug)]
struct TaskWork {
    task_id: String,
    instance_id: Option<String>,
    eligibility: EligibilityState,
    state: SchedulingDecisionState,
    rank: Option<TaskRank>,
    suggestions: Vec<DetectionSuggestion>,
    reasons: Vec<DecisionReason>,
    next_wake_unix_ms: Option<u64>,
    /// #503 WAKE fix round 1 (register §1.549; `contracts/scheduling/README.md`, "Below a pool's
    /// trigger line"): the earliest time its trigger's and its feedback stop's own boundaries end
    /// what lets it run now, their `PredicateEvaluation::end_unix_ms`: their part of
    /// `next_wake_unix_ms` with every regenerating pool's projection step left out by where it
    /// comes from, whatever its value. Only the asleep release reads it; never serialized.
    chance_end_unix_ms: Option<u64>,
    /// Idle plan first slice (the coordinator's ruling of 12-20): the end of the dispatch cooldown
    /// that defers it (`task_cooldown_active`), carried to [`TaskDecision::cooldown_until_unix_ms`];
    /// none on every other decision.
    cooldown_until_unix_ms: Option<u64>,
    /// The score breakdown of a candidate that reached the ranking; never serialized.
    record: Option<RankRecord>,
}

impl TaskWork {
    fn new(task_id: String, instance_id: String) -> Self {
        Self {
            task_id,
            instance_id: Some(instance_id),
            eligibility: EligibilityState::Unknown,
            state: SchedulingDecisionState::Deferred,
            rank: None,
            suggestions: Vec::new(),
            reasons: Vec::new(),
            next_wake_unix_ms: None,
            chance_end_unix_ms: None,
            cooldown_until_unix_ms: None,
            record: None,
        }
    }

    fn blocked_without_instance(task_id: String, blocked_reason: DecisionReason) -> Self {
        Self {
            task_id,
            instance_id: None,
            eligibility: EligibilityState::False,
            state: SchedulingDecisionState::Blocked,
            rank: None,
            suggestions: Vec::new(),
            reasons: vec![blocked_reason],
            next_wake_unix_ms: None,
            chance_end_unix_ms: None,
            cooldown_until_unix_ms: None,
            record: None,
        }
    }
}

/// The record is dropped and the wake kept unserialized: the decision shape is unchanged.
impl From<TaskWork> for TaskDecision {
    fn from(value: TaskWork) -> Self {
        Self {
            task_id: value.task_id,
            instance_id: value.instance_id,
            eligibility: value.eligibility,
            state: value.state,
            rank: value.rank,
            detection_suggestions: value.suggestions,
            reasons: value.reasons,
            next_wake_unix_ms: value.next_wake_unix_ms,
            cooldown_until_unix_ms: value.cooldown_until_unix_ms,
        }
    }
}

/// UPD-1 fix round 3 ([`InstanceHolds`]): a candidate of a held instance that the round settles
/// before asking the eligibility callback waits with the hold's reason and no wake, as the
/// callback's own deferral of it would; a fact refresh's names the hold's gate.
fn hold_unasked(
    hold: &WholeInstanceHold,
    refresh: bool,
    work_index: usize,
    work: &mut [TaskWork],
    refresh_gates: &mut BTreeMap<usize, RefreshGate>,
) {
    let task_work = &mut work[work_index];
    task_work.state = SchedulingDecisionState::Deferred;
    task_work.reasons.push(hold.reason.clone());
    task_work.next_wake_unix_ms = None;
    if refresh {
        refresh_gates.insert(
            work_index,
            RefreshGate::Temporary {
                gate: Some(hold.gate),
                wake: None,
            },
        );
    }
}

/// The settlement of a candidate behind its own instance's selected candidate, its instance not
/// held. SS-2h: a candidate of a capped block other than its head waits for the head: the block's
/// dispatch, or, when another candidate took the instance, the block's lead. Every other one waits
/// with `instance_already_selected` and no wake of its own; a fact refresh's names that gate.
/// Workflow #437 ORD-1b ("Order within one device"): `fit`, `(required_ms, remaining_ms)` of a
/// front member's contender walked before a pick that fitted, joins that reason as its values.
fn settle_behind_instance(
    candidate: &PlacementCandidate,
    fit: Option<(u64, u64)>,
    selected_blocks: &BTreeMap<String, (String, String)>,
    amounts: &ConsumptionAmounts,
    work: &mut [TaskWork],
    refresh_gates: &mut BTreeMap<usize, RefreshGate>,
) {
    if let Some(slot) = &candidate.capped {
        let head = match selected_blocks.get(&candidate.instance_id) {
            Some((pool_id, head)) if *pool_id == slot.pool_id => Some(head.as_str()),
            _ if slot.position > 0 => slot.lead.as_ref().map(|lead| lead.task_id.as_str()),
            _ => None,
        };
        if let Some(head) = head {
            let task_work = &mut work[candidate.work_index];
            match &slot.wait {
                // SS-2h fix 1: a fallback of the block, tried only once every candidate of the
                // block before it is refused, is held as its round holds it.
                Some(wait) => {
                    task_work.state = SchedulingDecisionState::Deferred;
                    task_work.reasons.push(wait.clone());
                    task_work.next_wake_unix_ms =
                        min_wake(task_work.next_wake_unix_ms, slot.wake_unix_ms);
                }
                // SCHED-C1f1 (SC1F-4): with the candidate's consumption of the pool when it is
                // read from a fact.
                None => task_work.reasons.push(consumption::with_values(
                    capped::not_head_reason(&slot.pool_id, head),
                    amounts.values(&candidate.task_id, &candidate.instance_id, &slot.pool_id),
                )),
            }
            return;
        }
    }
    let behind = match fit {
        None => reason(
            PolicyCode::InstanceAlreadySelected,
            "a higher-ranked task already owns this instance for the evaluation round",
        ),
        Some((required_ms, remaining_ms)) => device_order::walked_reason(required_ms, remaining_ms),
    };
    work[candidate.work_index].reasons.push(behind);
    if candidate.task_id == FACT_REFRESH_TASK_ID {
        refresh_gates.insert(
            candidate.work_index,
            RefreshGate::Temporary {
                gate: Some(PolicyCode::InstanceAlreadySelected.code()),
                wake: None,
            },
        );
    }
}

/// Workflow #411 B15 R2 (`contracts/remedies.md` section 5.3): once the allocation is known, a
/// requesting layer's hold (the plan's `policy_remedy_waiting`, placed by this evaluation or by
/// the host's callback) names the gate of the provider it waits for, and the root of a layer whose
/// every provider met a persistent gate is stopped instead (`policy_remedy_unavailable`,
/// `provider_unavailable`). Only a deferred decision whose last reason is the hold changes.
fn finish_remedy_holds(plan: &RemedyPlan, work: &mut [TaskWork]) {
    let finals = plan.finalized_reasons(|task_id, instance_id| {
        work.iter()
            .find(|entry| {
                entry.task_id == task_id && entry.instance_id.as_deref() == Some(instance_id)
            })
            .map(|entry| ProviderView {
                selected: entry.state == SchedulingDecisionState::Selected,
                last_code: entry
                    .reasons
                    .last()
                    .map(|reason| reason.outcome.code().clone()),
                next_wake_unix_ms: entry.next_wake_unix_ms,
            })
    });
    if finals.is_empty() {
        return;
    }
    for entry in work.iter_mut() {
        let Some(instance_id) = entry.instance_id.as_deref() else {
            continue;
        };
        let Some(planned) = finals.get(&(entry.task_id.clone(), instance_id.to_owned())) else {
            continue;
        };
        if entry.state != SchedulingDecisionState::Deferred {
            continue;
        }
        if let Some(last) = entry
            .reasons
            .last_mut()
            .filter(|last| last.outcome.is(PolicyCode::PolicyRemedyWaiting))
        {
            *last = planned.reason.clone();
            entry.next_wake_unix_ms = planned.next_wake_unix_ms;
        }
    }
}

/// Workflow #411 B8 (`contracts/remedies.md` section 4; `contracts/scheduling/v2/README.md`):
/// the schedule values one selected dispatch of a task that opts in to `dispatch_parameters`
/// hands its run. A value that cannot be known is absent, so the run's policy reads it as
/// unknown and its `on_unknown` decides. #506 S3 (register §1.565): `spend_bounded` is always
/// known, so every such dispatch carries at least it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DispatchSchedule {
    /// The least next occurrence of the task's counted clocks (as `clock_slot_view` counts
    /// them); absent without a counted clock or when none occurs again.
    next_occurrence_unix_ms: Option<u64>,
    /// The end of the instance's activity window at the evaluation.
    window_end_unix_ms: Option<u64>,
    /// The last round of the window: no counted clock occurs again before the window ends.
    last_in_window: Option<bool>,
    /// The last of today's budget: the daily budgets allow no further run today.
    last_daily_slot: Option<bool>,
    /// The runs the daily budgets still allow today after this one.
    daily_remaining: Option<u32>,
    /// #506 S3: whether anything of the evaluation bounds what the dispatch may spend.
    spend_bounded: bool,
}

/// The [`DispatchSchedule`] of a selected dispatch of `task` at `time`, `profile` the activity
/// profile its intent names, `daily_remaining` what the eligibility callback counted (none
/// when it counted nothing) and `spend_bounded` the score stage's answer for the candidate.
fn dispatch_schedule(
    task: &TaskSpec,
    state: Option<&TaskRuntimeSnapshot>,
    profile: Option<&ActivityProfile>,
    time: EvaluationTime,
    daily_remaining: Option<u32>,
    spend_bounded: bool,
) -> PolicyEvaluationResult<DispatchSchedule> {
    // `None` without a counted clock; `Some(None)` when no counted clock occurs again.
    let next_occurrence = clock_slot_view(task, state, time)?.map(|view| view.next_occurrence);
    let window_end = profile
        .map(|profile| activity_window_at(profile, time.unix_ms))
        .transpose()?
        .flatten()
        .map(|window| window.until_unix_ms);
    let last_in_window = next_occurrence
        .zip(window_end)
        .map(|(next, end)| next.is_none_or(|next| next >= end));
    Ok(DispatchSchedule {
        next_occurrence_unix_ms: next_occurrence.flatten(),
        window_end_unix_ms: window_end,
        last_in_window,
        last_daily_slot: daily_remaining.map(|remaining| remaining == 0),
        daily_remaining,
        spend_bounded,
    })
}

/// The `policy_dispatch_parameters` reason of a selected dispatch: the remedy plan's (Workflow
/// #411 B15 R2) with the schedule values of Workflow #411 B8 and the spend values of SS-6 added,
/// or a reason of those values alone when the plan gives none. Without a schedule (a task that
/// does not opt in) an empty spend adds nothing, so the reason is then exactly the plan's, or
/// none. #506 S3 (register §1.565): a schedule always adds its `spend_bounded`, after B8's values.
fn dispatch_parameters_reason(
    parameters: Option<&DecisionReason>,
    schedule: Option<DispatchSchedule>,
    spend: Option<&crate::resource_targets::SpendValues>,
) -> Option<DecisionReason> {
    let spend = spend.filter(|spend| !spend.is_empty());
    if schedule.is_none() && spend.is_none() {
        return parameters.cloned();
    }
    let mut outcome = parameters.map_or_else(
        || Outcome::new(PolicyCode::PolicyDispatchParameters),
        |parameters| parameters.outcome.clone(),
    );
    if let Some(schedule) = schedule {
        if let Some(next) = schedule.next_occurrence_unix_ms {
            outcome = outcome.next_occurrence_unix_ms(next);
        }
        if let Some(end) = schedule.window_end_unix_ms {
            outcome = outcome.window_end_unix_ms(end);
        }
        if let Some(last) = schedule.last_in_window {
            outcome = outcome.last_in_window(last);
        }
        if let Some(last) = schedule.last_daily_slot {
            outcome = outcome.last_daily_slot(last);
        }
        if let Some(remaining) = schedule.daily_remaining {
            outcome = outcome.daily_remaining(remaining);
        }
        outcome = outcome.spend_bounded(schedule.spend_bounded);
    }
    if let Some(spend) = spend {
        outcome = spend.add_to(outcome);
    }
    Some(DecisionReason {
        detail: outcome.to_string(),
        outcome,
    })
}

/// How one candidate's `total_score` was put together (Workflow #308 RT-S1c). Written when the
/// candidate is built and completed by the score stage; it only feeds the dispatch decision
/// record and is never serialized.
#[derive(Debug, Clone)]
struct RankRecord {
    /// `total_score` before the score stage.
    base_total: i64,
    /// `None` when the score stage left the candidate untouched.
    stage: Option<StageRecord>,
    /// Every candidate of an instance with an active v2 resource target policy; on another
    /// instance every candidate a base term weighs, unless a v1 target applies to it (SS-1).
    resources: Option<ResourceRecord>,
    promoted: bool,
    affinity: bool,
    tie_breaker: u64,
    /// SS-2: the candidate's tie-break key, printed when a tie was broken.
    tie: TieKey,
    /// SS-2: the chain head whose priority and strategic weight the candidate ranks with.
    chain_head: Option<String>,
    /// SS-2b: a judged candidate's known net benefit B and expected duration E.
    benefit: Option<KnownBenefit>,
}

/// SS-2b (register §1.225): whether the catalog marks a task as judged by its net benefit. A
/// catalog with no mark ranks every candidate exactly as before.
fn benefit_tiers(catalog: &CompiledCatalog) -> bool {
    catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .any(TaskSpec::is_benefit_judged)
}

/// SS-2 (register §1.222): the allocation order of the round's candidates. `promoted` first, then
/// the higher `total_score`, then `affinity`, as before; a tie left there goes to the candidate
/// closer to losing its eligibility, then the one with more conditions, then the one declared
/// first ([`TieKey::order`]); the deterministic hash and the ids keep the order total across
/// instances, where one task's declared position is the same.
///
/// SS-2b (register §1.225; Alice's ruling 104 points 1 and 3): with `tiers` (a catalog that marks
/// a task `benefit_judged`), `promoted` first, then the tier: the maintenance tier (every task the
/// catalog does not mark, the Runtime's own reading included) before the business tier (the marked
/// tasks); within a tier the unjudged candidates first, in the order above, then the judged ones
/// by their net benefit per expected millisecond `B ÷ E`, the higher first
/// ([`KnownBenefit::order`]), then `affinity` and the same tie-break. The handwritten priority no
/// longer orders judged candidates of one tier. Without `tiers` the order is the one of before,
/// byte for byte.
///
/// SS-2d (register §1.235; design `rd-1031/design-acm-price-addendum2.1.md` §7.3): a candidate
/// the benefit gate released within its rounding error (`zero_tier`) is the last part of the
/// business tier, after every unjudged and every positive judged candidate of every instance,
/// and a promotion does not lift it; among them `affinity`, the tie-break and the hash decide.
/// So it runs only where nothing else of its instance is chosen, and it takes no shared run
/// slot and no reserve room from a candidate before it. A round with no released candidate
/// orders as before.
///
/// SS-2f (register §1.288; Alice's answer K2 to question 137; design
/// `rd-1031/design-acm-price-addendum2.1.md` §5.4): with `tiers`, two business candidates of
/// different instances go by their instances' `turns` ([`InstanceTurns::order`]): the instance
/// whose most recent policy dispatch is the earliest first, one never dispatched before every
/// dispatched one, then the smaller instance id. It comes after the zero tier's place, so among
/// the promoted, the positive and the released candidates alike; within an instance the order
/// above stays, and the maintenance tier and a catalog without `tiers` order as before.
///
/// SS-2h (register §1.289; layout 乙): the candidates of one capped pool's block on an instance
/// (`capped`) each take their block's lead's fields ([`capped::assign_leads`]), so the block stays
/// together at the lead's place, in the block's order; every other candidate orders by its own
/// fields, as before.
fn allocation_order(
    left: &PlacementCandidate,
    right: &PlacementCandidate,
    tiers: bool,
    turns: &InstanceTurns<'_>,
) -> std::cmp::Ordering {
    let (left_view, right_view) = (OrderView::of(left), OrderView::of(right));
    let (left, right) = (&left_view, &right_view);
    let promoted = (right.promoted && !right.zero_tier).cmp(&(left.promoted && !left.zero_tier));
    let value = if tiers {
        promoted
            .then_with(|| left.business.cmp(&right.business))
            .then_with(|| left.zero_tier.cmp(&right.zero_tier))
            .then_with(|| {
                if left.business && right.business {
                    turns.order(left.instance_id, right.instance_id)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| left.benefit.is_some().cmp(&right.benefit.is_some()))
            .then_with(|| match (&left.benefit, &right.benefit) {
                (Some(left), Some(right)) => left.order(right),
                _ if left.zero_tier && right.zero_tier => std::cmp::Ordering::Equal,
                _ => right.total_score.cmp(&left.total_score),
            })
    } else {
        promoted.then_with(|| right.total_score.cmp(&left.total_score))
    };
    value
        .then_with(|| right.affinity.cmp(&left.affinity))
        .then_with(|| left.tie.order(right.tie))
        .then_with(|| left.tie_breaker.cmp(&right.tie_breaker))
        .then_with(|| left.task_id.cmp(right.task_id))
        .then_with(|| left.instance_id.cmp(right.instance_id))
        .then_with(|| left.position.cmp(&right.position))
}

/// The fields [`allocation_order`] reads of one candidate: its own, or (SS-2h) its capped block's
/// lead's with its place in the block.
struct OrderView<'a> {
    promoted: bool,
    business: bool,
    zero_tier: bool,
    benefit: Option<KnownBenefit>,
    total_score: i64,
    affinity: bool,
    tie: &'a TieKey,
    tie_breaker: u64,
    task_id: &'a str,
    instance_id: &'a str,
    position: usize,
}

impl<'a> OrderView<'a> {
    fn of(candidate: &'a PlacementCandidate) -> Self {
        match candidate
            .capped
            .as_ref()
            .and_then(|slot| slot.lead.as_ref().map(|lead| (slot.position, lead)))
        {
            Some((position, lead)) => Self {
                promoted: lead.promoted,
                business: lead.business,
                zero_tier: lead.zero_tier,
                benefit: lead.benefit,
                total_score: lead.total_score,
                affinity: lead.affinity,
                tie: &lead.tie,
                tie_breaker: lead.tie_breaker,
                task_id: &lead.task_id,
                instance_id: &candidate.instance_id,
                position,
            },
            None => Self {
                promoted: candidate.promoted,
                business: candidate.business,
                zero_tier: candidate.zero_tier,
                benefit: candidate.benefit,
                total_score: candidate.rank.total_score,
                affinity: candidate.affinity,
                tie: &candidate.tie,
                tie_breaker: candidate.tie_breaker,
                task_id: &candidate.task_id,
                instance_id: &candidate.instance_id,
                position: 0,
            },
        }
    }
}

/// The score stage's terms of one staged candidate.
#[derive(Debug, Clone)]
struct StageRecord {
    score: Option<i64>,
    utility: i64,
    offset: i64,
    /// An applied resource target: `(id, mode, task target score)`.
    target: Option<(String, TargetMode, u64)>,
    /// An applied override superseded the selection score (and, unless a v2 override keeps
    /// it, the manual offset).
    superseded: bool,
}

/// A candidate's resource term under an active v2 policy (Workflow #335 S2b), or its base term
/// alone on another instance (SS-1).
#[derive(Debug, Clone)]
struct ResourceRecord {
    /// `R`, zero for a candidate nothing of the policy weighs.
    term: u64,
    /// The effective override's target id.
    override_id: Option<String>,
    /// The manual offset stays in the effective score: always but under a `supersede` override.
    offset_kept: bool,
}

impl ResourceRecord {
    fn new(term: &crate::resource_targets::ResourceTerm) -> Self {
        Self {
            term: term.term_milli,
            override_id: term.override_target.as_ref().map(|(id, _)| id.clone()),
            offset_kept: !matches!(term.override_target, Some((_, ManualOffset::Supersede))),
        }
    }
}

/// The longest reason chain admission accepts; a longer one fails it fatally.
const MAX_REASON_CHAIN_LENGTH: usize = 128;
/// At most this many related candidates are listed in one dispatch decision record.
const MAX_DECISION_RECORD_CANDIDATES: usize = 8;
/// A decision record detail over `MAX_TEXT_BYTES` keeps at most this many bytes before the mark.
const TRUNCATED_DETAIL_BYTES: usize = 1_010;
const TRUNCATION_MARK: &str = "…[truncated]";

/// Closes the round's explanations. First every decision left without a reason is settled with
/// `decision_reason_missing` (Workflow #386 SR-6a), so no record below names `none`. Then the
/// dispatch decision record is appended after `rank_assigned` on every selected chain (Workflow
/// #308 RT-S1c), and each selected decision's reasons are kept equal to its chain:
/// `rank_breakdown`, `decision_record`, then `decision_candidate_not_selected` (with the
/// candidate's `task_id`, `why`, `decision_state` and `eligibility`, Workflow #411 A26) for at
/// most eight related candidates. A chain without room for the first two appends nothing and
/// says so in `rank_assigned`'s detail. No other decision gains a reason.
fn append_decision_records(
    work: &mut [TaskWork],
    reason_chains: &mut [DecisionReasonChain],
    selected: &[(usize, usize)],
    target_policies: &BTreeMap<String, InstanceTargetPolicy>,
) -> PolicyEvaluationResult<()> {
    settle_decisions_left_without_reason(work);
    for &(chain_index, work_index) in selected {
        let length = reason_chains
            .get(chain_index)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid("a selected decision has no reason chain")
            })?
            .reasons
            .len();
        let room = MAX_REASON_CHAIN_LENGTH.saturating_sub(length);
        let record = if room >= 2 {
            Some(decision_record(
                work,
                work_index,
                target_policies,
                room - 2,
            )?)
        } else {
            None
        };
        let chain = &mut reason_chains[chain_index].reasons;
        match record {
            Some(record) => chain.extend(record),
            None => {
                let ranked = chain
                    .last_mut()
                    .filter(|reason| reason.outcome.is(PolicyCode::RankAssigned))
                    .ok_or_else(|| {
                        PolicyEvaluationError::invalid(
                            "a selected reason chain does not end with rank_assigned",
                        )
                    })?;
                ranked.detail = bounded_detail(format!(
                    "{}; decision_record omitted: reason chain at {length}/{MAX_REASON_CHAIN_LENGTH}",
                    ranked.detail
                ));
            }
        }
        work[work_index].reasons.clone_from(chain);
    }
    Ok(())
}

/// Workflow #386 SR-6a (scheduling model v1.4.2 §8.2 item 2): every decision that is not
/// selected carries at least one reason, its last one being why it does not run. A path that left
/// one without any reason is a programming error. The decision gets `decision_reason_missing`
/// (error; `task_id`, `instance_id`) and stays unselected; an eligible one is deferred. The round
/// goes on, and the gap is visible in the decision and in every dispatch decision record that
/// lists it.
fn settle_decisions_left_without_reason(work: &mut [TaskWork]) {
    for entry in work.iter_mut() {
        // SCHED-C1f1 (SC1F-4): the warning `consumption_fact_unusable` opens a decision and never
        // settles it, so a decision with no other reason is one left without a reason.
        let settled = entry
            .reasons
            .iter()
            .any(|reason| !reason.outcome.is(PolicyCode::ConsumptionFactUnusable));
        if entry.state == SchedulingDecisionState::Selected || settled {
            continue;
        }
        // Only `TaskWork::blocked_without_instance` builds a decision without an instance, and
        // always with its reason.
        let Some(instance_id) = entry.instance_id.as_deref() else {
            continue;
        };
        let detail = format!("task_id={} instance_id={instance_id}", entry.task_id);
        let outcome = Outcome::new(SchedulingRulePolicyCode::DecisionReasonMissing)
            .task_id(entry.task_id.as_str())
            .instance_id(instance_id);
        entry.reasons.push(reason_with(outcome, detail));
        if entry.state == SchedulingDecisionState::Eligible {
            entry.state = SchedulingDecisionState::Deferred;
        }
    }
}

/// A work entry's rank and rank record, when it reached the ranking.
fn ranked_view(entry: &TaskWork) -> PolicyEvaluationResult<Option<(&TaskRank, &RankRecord)>> {
    match (&entry.rank, &entry.record) {
        (Some(rank), Some(record)) => Ok(Some((rank, record))),
        (_, None) => Ok(None),
        (None, Some(_)) => Err(PolicyEvaluationError::invalid(format!(
            "task '{}' has a rank record without a rank",
            entry.task_id
        ))),
    }
}

/// The decision record of the selected entry `work[work_index]`: its breakdown, the instance's
/// target policy and its related candidates, every work entry of the same instance but itself,
/// ranked ones first by total descending, then the rest, each by task id; `candidate_room`
/// bounds how many are listed. The unlisted ones are counted by their last reason code, in the
/// detail and in `decision_record`'s `omitted_why` value.
fn decision_record(
    work: &[TaskWork],
    work_index: usize,
    target_policies: &BTreeMap<String, InstanceTargetPolicy>,
    candidate_room: usize,
) -> PolicyEvaluationResult<Vec<DecisionReason>> {
    let winner = &work[work_index];
    let instance_id = winner
        .instance_id
        .as_deref()
        .ok_or_else(|| PolicyEvaluationError::invalid("a selected decision has no instance"))?;
    let (rank, record) = ranked_view(winner)?.ok_or_else(|| {
        PolicyEvaluationError::invalid(format!(
            "selected task '{}' has no rank record",
            winner.task_id
        ))
    })?;
    let mut related = Vec::new();
    for (index, entry) in work.iter().enumerate() {
        if index != work_index && entry.instance_id.as_deref() == Some(instance_id) {
            related.push((entry, ranked_view(entry)?));
        }
    }
    related.sort_by(|(left, left_view), (right, right_view)| {
        match (left_view, right_view) {
            (Some((left_rank, _)), Some((right_rank, _))) => {
                right_rank.total_score.cmp(&left_rank.total_score)
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| left.task_id.cmp(&right.task_id))
    });
    let lead = related
        .first()
        .and_then(|(_, view)| *view)
        .map(|(related_rank, _)| {
            i128::from(rank.total_score) - i128::from(related_rank.total_score)
        });
    let shown = related
        .len()
        .min(MAX_DECISION_RECORD_CANDIDATES)
        .min(candidate_room);
    let mut omitted_why = BTreeMap::<CodeStr, usize>::new();
    for (entry, _) in &related[shown..] {
        *omitted_why.entry(last_reason_code(entry)).or_default() += 1;
    }
    // Workflow #411 A26: the unlisted candidates' count per why, in ascending code order, also
    // as a value; left out when every related candidate is listed.
    let mut record_outcome = Outcome::new(PolicyCode::DecisionRecord);
    if !omitted_why.is_empty() {
        let mut counts = Vec::with_capacity(omitted_why.len());
        for (why, count) in &omitted_why {
            counts.push(Record::new().why(registered_why(why)?).count(*count));
        }
        record_outcome = record_outcome.omitted_why(counts);
    }
    let mut reasons = Vec::with_capacity(2 + shown);
    // SS-2b (register §1.225): a judged winner's net benefit B and expected duration E are values
    // of its breakdown; every other breakdown keeps its outcome as before.
    let mut breakdown = Outcome::new(PolicyCode::RankBreakdown);
    if let Some(benefit) = &record.benefit {
        breakdown = breakdown
            .benefit_milli(benefit.benefit_milli)
            .expected_duration_ms(benefit.expected_duration_ms);
    }
    reasons.push(reason_with(
        breakdown,
        bounded_detail(rank_breakdown_detail(rank, record, lead)),
    ));
    reasons.push(reason_with(
        record_outcome,
        bounded_detail(decision_record_detail(
            &target_policy_field(target_policies.get(instance_id)),
            related.len(),
            shown,
            &omitted_why,
        )),
    ));
    for (entry, view) in &related[..shown] {
        let why = last_reason_code(entry);
        let state = decision_state_token(entry.state);
        let eligibility = eligibility_token(entry.eligibility);
        let detail = match view {
            Some((related_rank, related_record)) => {
                let behind_by = i128::from(rank.total_score) - i128::from(related_rank.total_score);
                let mut detail = format!(
                    "why={why} state={state} total={} behind_by={behind_by} {} promoted={} tie_breaker={}",
                    related_rank.total_score,
                    rank_terms(
                        related_rank,
                        related_record.stage.as_ref(),
                        related_record.resources.as_ref()
                    ),
                    u8::from(related_record.promoted),
                    related_record.tie_breaker
                );
                push_ss2_fields(&mut detail, related_record, behind_by == 0);
                detail
            }
            None => format!("why={why} state={state} eligibility={eligibility}"),
        };
        // Workflow #411 A26: why, state and eligibility are persisted values as well.
        reasons.push(reason_with(
            Outcome::new(PolicyCode::DecisionCandidateNotSelected)
                .task_id(entry.task_id.as_str())
                .why(registered_why(&why)?)
                .decision_state(state)
                .eligibility(eligibility),
            bounded_detail(detail),
        ));
    }
    Ok(reasons)
}

/// Workflow #411 A26: the registered code a `why` names, to carry it as a `code` value. The
/// evaluator writes every reason from a registry, so the catalog this build embeds lists it; a
/// spelling it does not list fails the evaluation instead of a record without its `why`.
fn registered_why(why: &CodeStr) -> PolicyEvaluationResult<Code> {
    why.registered().ok_or_else(|| {
        PolicyEvaluationError::invalid(format!(
            "the reason '{why}' that settled a related candidate is not a code of the outcome catalog"
        ))
    })
}

/// Every path that leaves a candidate unselected ends with the reason that settled it, and a
/// decision left without one has been given `decision_reason_missing` before any record names it
/// (`settle_decisions_left_without_reason`), so `why` is never `none` (Workflow #386 SR-6a).
fn last_reason_code(entry: &TaskWork) -> CodeStr {
    entry.reasons.last().map_or_else(
        || CodeStr::from(SchedulingRulePolicyCode::DecisionReasonMissing.code()),
        |reason| reason.outcome.code().clone(),
    )
}

/// The ranking terms shared by `rank_breakdown` and a ranked `decision_candidate_not_selected`.
/// Under an active v2 policy `target` is the candidate's resource term `R`.
fn rank_terms(
    rank: &TaskRank,
    stage: Option<&StageRecord>,
    resources: Option<&ResourceRecord>,
) -> String {
    format!(
        "priority={} aging_ms={} strategic_milli={} urgency_milli={} contention={} effective={} score={} utility={} offset={} target={}",
        rank.priority,
        rank.aging_ms,
        rank.strategic_weight_milli,
        rank.urgency_milli,
        rank.contention_penalty,
        rank.effective_milli,
        optional_milli(stage.and_then(|stage| stage.score)),
        stage.map_or(0, |stage| stage.utility),
        stage.map_or(0, |stage| stage.offset),
        match resources {
            Some(resources) => resources.term.to_string(),
            None => stage
                .and_then(|stage| stage.target.as_ref())
                .map_or_else(|| "none".to_owned(), |(_, _, score)| score.to_string()),
        },
    )
}

/// `saturated` compares the total with the unsaturated sum of its terms. `lead` is the total
/// minus the highest total among the instance's other rank-recorded entries, `score_deferred`
/// ones included: negative when the winner was promoted above a higher total or a higher-total
/// entry was deferred by score, host budget or admission eligibility, and possibly positive
/// while a better-ranked (promoted) entry was deferred.
fn rank_breakdown_detail(rank: &TaskRank, record: &RankRecord, lead: Option<i128>) -> String {
    let stage = record.stage.as_ref();
    let resources = record.resources.as_ref();
    // Under an active v2 policy `target_id` names the effective override, `*` otherwise.
    let (target_id, mode) = match resources {
        Some(ResourceRecord {
            override_id: Some(id),
            ..
        }) => (id.as_str(), "override"),
        Some(_) => ("*", "adjust"),
        None => stage
            .and_then(|stage| stage.target.as_ref())
            .map_or(("-", "-"), |(id, mode, _)| {
                (id.as_str(), crate::resource_targets::mode_name(*mode))
            }),
    };
    let unsaturated = i128::from(rank.priority) * 1_000_000
        + i128::from(rank.aging_ms)
        + i128::from(rank.strategic_weight_milli) * 1_000
        + i128::from(rank.urgency_milli) * 1_000
        - i128::from(rank.contention_penalty)
        + i128::from(rank.effective_milli) * 1_000;
    let mut detail = format!(
        "total={} base={} {} target_id={target_id} mode={mode} superseded={} promoted={} affinity={} tie_breaker={} saturated={} lead={}",
        rank.total_score,
        record.base_total,
        rank_terms(rank, stage, resources),
        u8::from(stage.is_some_and(|stage| stage.superseded)),
        u8::from(record.promoted),
        u8::from(record.affinity),
        record.tie_breaker,
        u8::from(unsaturated != i128::from(rank.total_score)),
        lead.map_or_else(|| "none".to_owned(), |lead| lead.to_string()),
    );
    if let Some(resources) = resources {
        detail.push_str(&format!(" offset_kept={}", u8::from(resources.offset_kept)));
    }
    push_ss2_fields(&mut detail, record, lead == Some(0));
    // SCHED-C1a (register §1.299): a judged winner whose B came from a fixed value names it after
    // its B and E.
    if let Some(value) = record.benefit.and_then(|benefit| benefit.fixed_value_milli) {
        detail.push_str(&format!(" fixed_value_milli={value}"));
    }
    detail
}

/// SS-2 (register §1.222): ` chain_head=<task id>` for a candidate that ranks with its chain
/// head's priority and strategic weight, and, when `tied` (its total equals the other one's, so
/// the tie-break decided), its tie-break key. A candidate in no chain window and no tie keeps
/// its detail byte for byte.
fn push_ss2_fields(detail: &mut String, record: &RankRecord, tied: bool) {
    if let Some(head) = &record.chain_head {
        detail.push_str(&format!(" chain_head={head}"));
    }
    if tied {
        detail.push(' ');
        detail.push_str(&record.tie.detail());
    }
    // SS-2b: a judged candidate's net benefit and expected duration; absent for every other.
    if let Some(benefit) = &record.benefit {
        detail.push_str(&benefit.detail());
    }
}

/// The instance's stored target policy as its version `sha@applied_at`, or its state.
fn target_policy_field(policy: Option<&InstanceTargetPolicy>) -> String {
    let mut field = match policy.and_then(|policy| policy.state.as_ref()) {
        Some(TargetPolicyState::Active {
            policy_sha256,
            applied_at_unix_ms,
            ..
        }) => format!("active:{policy_sha256}@{applied_at_unix_ms}"),
        Some(TargetPolicyState::Expired {
            policy_sha256,
            applied_at_unix_ms,
            ..
        }) => format!("expired:{policy_sha256}@{applied_at_unix_ms}"),
        Some(TargetPolicyState::Unreadable { code }) => format!("unreadable:{code}"),
        Some(TargetPolicyState::ActiveV2 {
            policy_sha256,
            applied_at_unix_ms,
            ..
        }) => format!("active.v2:{policy_sha256}@{applied_at_unix_ms}"),
        Some(TargetPolicyState::ExpiredV2 {
            policy_sha256,
            applied_at_unix_ms,
            ..
        }) => format!("expired.v2:{policy_sha256}@{applied_at_unix_ms}"),
        None => "none".to_owned(),
    };
    if let Some((scope_kind, observed_at_unix_ms)) = policy.and_then(|policy| policy.ignored) {
        field.push_str(&format!(" ignored={scope_kind}@{observed_at_unix_ms}"));
    }
    field
}

/// `omitted_why` lists `<code>:<count>` in ascending code order, counted while joining so the
/// whole detail stays within 1010 bytes; the codes that do not fit fold into `+<n>more`.
fn decision_record_detail(
    targets: &str,
    related: usize,
    shown: usize,
    omitted_why: &BTreeMap<CodeStr, usize>,
) -> String {
    let mut detail = format!(
        "targets={targets} related={related} shown={shown} omitted={} omitted_why=",
        related - shown
    );
    if omitted_why.is_empty() {
        detail.push_str("none");
        return detail;
    }
    let items = omitted_why
        .iter()
        .map(|(code, count)| format!("{code}:{count}"))
        .collect::<Vec<_>>();
    for (index, item) in items.iter().enumerate() {
        let separator = usize::from(index > 0);
        let rest = items.len() - index - 1;
        // Room for the fold marker should a later code not fit.
        let reserve = if rest == 0 {
            0
        } else {
            format!(",+{rest}more").len()
        };
        if detail.len() + separator + item.len() + reserve > TRUNCATED_DETAIL_BYTES {
            if separator == 1 {
                detail.push(',');
            }
            detail.push_str(&format!("+{}more", items.len() - index));
            break;
        }
        if separator == 1 {
            detail.push(',');
        }
        detail.push_str(item);
    }
    detail
}

/// A detail over `MAX_TEXT_BYTES` is cut at a character boundary to at most 1010 bytes and
/// marked `…[truncated]`, 1024 bytes at most.
fn bounded_detail(mut detail: String) -> String {
    if detail.len() <= MAX_TEXT_BYTES {
        return detail;
    }
    let mut end = TRUNCATED_DETAIL_BYTES;
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    detail.truncate(end);
    detail.push_str(TRUNCATION_MARK);
    detail
}

/// The decision state's token, the one a decision record's detail prints and its
/// `decision_state` value carries (Workflow #411 A26).
const fn decision_state_token(state: SchedulingDecisionState) -> DecisionStateToken {
    match state {
        SchedulingDecisionState::Eligible => DecisionStateToken::Eligible,
        SchedulingDecisionState::Deferred => DecisionStateToken::Deferred,
        SchedulingDecisionState::Blocked => DecisionStateToken::Blocked,
        SchedulingDecisionState::Selected => DecisionStateToken::Selected,
    }
}

/// The eligibility's token, the one a decision record's detail prints and its `eligibility`
/// value carries (Workflow #411 A26).
const fn eligibility_token(eligibility: EligibilityState) -> EligibilityToken {
    match eligibility {
        EligibilityState::True => EligibilityToken::True,
        EligibilityState::False => EligibilityToken::False,
        EligibilityState::Unknown => EligibilityToken::Unknown,
    }
}

#[derive(Debug)]
struct PlacementCandidate {
    work_index: usize,
    task_id: String,
    instance_id: String,
    host_id: String,
    operation_id: String,
    procedure_ref: String,
    expected_duration_ms: u64,
    yield_points: Vec<String>,
    load_profile: LoadProfile,
    load: ResourceLoad,
    rank: TaskRank,
    affinity: bool,
    /// Set by the score stage; a promoted candidate ranks ahead of every other candidate.
    promoted: bool,
    /// The task's declared value; absent means no utility term.
    value_milli: Option<u32>,
    /// The last settled run's duration for this task on this instance.
    last_duration_ms: Option<u64>,
    /// SCH-M ED-1: the pair's expected duration E, when its snapshot carries one; then
    /// `expected_duration_ms` is E and the cost is E.
    expected_runtime_ms: Option<u64>,
    tie_breaker: u64,
    /// SS-2: the tie-break key ([`allocation_order`]).
    tie: TieKey,
    /// SS-2: the chain head the candidate ranks with, while it is in that head's run window.
    chain_head: Option<String>,
    /// SS-2b: the catalog marks its task `benefit_judged`: a business task, of the business tier
    /// (Alice's ruling 104 point 1), which ranks after the maintenance tier.
    business: bool,
    /// SS-2b: a business task that is no manual request and, SS-2e (register §1.229), does not
    /// continue a chain through a business link (no link walked up to its chain head, the head
    /// included, is marked; a candidate in no chain window has none): its net benefit decides
    /// whether and where it ranks. A successor of maintenance links alone is judged.
    judged: bool,
    /// SS-2b: a judged candidate's known positive net benefit, set by the benefit gate.
    benefit: Option<KnownBenefit>,
    /// SS-2d (register §1.235): a judged candidate within its rounding error that the benefit gate
    /// released (`zero_tier: released`): the allocation takes it after every unjudged and every
    /// positive judged candidate of the business tier ([`allocation_order`]).
    zero_tier: bool,
    /// SS-2h (register §1.289): the candidate is one of a capped pool's block on its instance:
    /// the allocation keeps the block together at its lead's place, and its dispatch carries
    /// `capped_spend`.
    capped: Option<capped::CappedSlot>,
    facts_fresh_until_unix_ms: Option<u64>,
    activity_profile_id: String,
    daily_limit: Option<u32>,
    window_iteration_limit: Option<u32>,
    max_runtime_ms: Option<u64>,
}

enum PlacementResult {
    Candidate(Box<PlacementCandidate>),
    Blocked(DecisionReason),
}

struct PlacementContext<'a> {
    profiles: &'a [ActivityProfile],
    pool_specs: &'a BTreeMap<&'a str, &'a PoolSpec>,
    pool_values: &'a PoolValues<'a>,
    hosts: &'a BTreeMap<&'a str, HostView>,
    time: EvaluationTime,
    seed: u64,
    /// SS-2: every catalog task by id, with its position in the catalog.
    tasks: &'a BTreeMap<&'a str, (usize, &'a TaskSpec)>,
    /// SS-2: the task snapshots as a gate reads another task (after the time-validity
    /// projection).
    task_states: &'a BTreeMap<(&'a str, &'a str), &'a TaskRuntimeSnapshot>,
    /// SS-2: each task's own last result, as its own gates read it (Workflow #411 P19).
    last_results: &'a BTreeMap<(&'a str, &'a str), &'a TaskRuntimeSnapshot>,
    /// SS-2: the facts the gates read, after the time-validity projection.
    facts: &'a EvaluationFacts,
    timeline_events: &'a BTreeMap<&'a str, &'a TimelineEvent>,
    /// SS-2f: each instance's most recent policy dispatch, which orders the business tier across
    /// instances.
    turns: &'a InstanceTurns<'a>,
    /// SCHED-C1e (register §1.299 SC1-12): the lines each instance's `scheduling.pool_lines`
    /// gives its pools, read before the catalog's ([`capped`]); none outside the Runtime's
    /// cycle.
    instance_lines: &'a InstancePoolLines,
    /// #455 SL3 (register §1.559): the lines in effect on each instance's pools whose spending a
    /// line governs, read from the stored records by the walk that leaves them out of what is
    /// weighed ([`crate::resource_targets::weighed_policies_and_lines`]); the benefit gate presses
    /// their spenders below them ([`benefit`]).
    stored_lines: &'a crate::resource_targets::StoredSpendLines,
    /// #428 SCHED-C1f1 (register §1.303 SC1F-2): the amounts in effect of the consumptions read
    /// from a fact, resolved once for the evaluation ([`consumption::resolve`]).
    amounts: &'a ConsumptionAmounts,
    /// #428 S168-LB1a: the keys the Runtime's projection left out for each instance; they raise
    /// no fact refresh demand ([`LeftOutFacts`]). None outside the Runtime's cycle.
    left_out: &'a LeftOutFacts,
    /// #503 WAKE (register §1.549): the instances the Runtime names asleep that the evaluation
    /// judges as available ([`InstanceHolds::judge_asleep_as_available`]), which the pools' lines and
    /// the benefit gate read for a consumer below a regenerating pool's trigger line. None outside
    /// the Runtime's cycle.
    asleep: &'a BTreeSet<String>,
}

impl PlacementContext<'_> {
    /// SS-2: the task's own last result on `instance`.
    fn last_result(
        &self,
        task: &TaskSpec,
        instance: &InstanceSnapshot,
    ) -> Option<&TaskRuntimeSnapshot> {
        self.last_results
            .get(&(task.id.as_str(), instance.instance_id.as_str()))
            .copied()
    }

    /// SS-2: the chain head `task` ranks with on `instance`, while it is in that head's run
    /// window; SS-2e: and whether a link walked up to it is a business task.
    fn chain_head(
        &self,
        task: &TaskSpec,
        instance: &InstanceSnapshot,
    ) -> Option<tie_break::ChainWalk<'_>> {
        tie_break::chain_head(
            task,
            &instance.instance_id,
            self.last_result(task, instance),
            self.tasks,
            self.task_states,
        )
    }
}

fn build_candidate(
    work_index: usize,
    task: &TaskSpec,
    task_state: Option<&TaskRuntimeSnapshot>,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'_>,
    facts_fresh_until_unix_ms: Option<u64>,
) -> PolicyEvaluationResult<PlacementResult> {
    if !instance.available {
        return Ok(PlacementResult::Blocked(reason(
            PolicyCode::InstanceUnavailable,
            "the instance is unavailable",
        )));
    }
    let task_override = instance_override(task, instance);
    if let Some(blocked) = pair_blocked(task, task_override, instance) {
        return Ok(PlacementResult::Blocked(blocked));
    }

    // RR-1 (register §1.221): the intent's profile and expected duration, as the immediate-rerun
    // predicate reads them.
    let Some(terms) = dispatch_terms(context.profiles, task, instance, task_state) else {
        return Ok(PlacementResult::Blocked(reason(
            PolicyCode::ActivityProfileMissing,
            format!(
                "instance '{}' has no matching activity profile",
                instance.instance_id
            ),
        )));
    };

    let (load_profile, load, host) = placed_load(task, task_override, instance, context)?;
    // Workflow #427-B: the task's own load against the host as the round starts. The heavy
    // dispatches admitted or running may already take every heavy-scene slot; nothing chosen in
    // the round counts yet, the round has not chosen anything.
    if load.heavy && host.admitted_heavy_dispatches >= host.heavy_dispatch_limit {
        return Ok(PlacementResult::Blocked(slot_reason(
            PolicyCode::HeavySceneBudgetExhausted,
            host.admitted_heavy_dispatches,
            0,
            host.heavy_dispatch_limit,
            &format!("host '{}' heavy-scene slots", instance.host_id),
        )));
    }
    if !host.fits_capacity(load) {
        return Ok(PlacementResult::Blocked(reason(
            PolicyCode::HostCapacityInsufficient,
            format!(
                "host '{}' cannot satisfy the task load profile",
                instance.host_id
            ),
        )));
    }

    // SS-2: a successor in its chain head's run window ranks with the head's priority and weight.
    let chain = context.chain_head(task, instance);
    let chain_head = chain.map(|walk| walk.head);
    let rank = placed_rank(
        task,
        task_override,
        task_state,
        instance,
        context,
        load,
        host,
        chain_head,
    )?;
    let declared = context
        .tasks
        .get(task.id.as_str())
        .map_or(usize::MAX, |(index, _)| *index);
    let tie = tie_break::tie_key(
        task,
        context.last_result(task, instance),
        instance,
        context,
        terms.expected_duration_ms,
        declared,
    );

    Ok(PlacementResult::Candidate(Box::new(PlacementCandidate {
        work_index,
        task_id: task.id.clone(),
        instance_id: instance.instance_id.clone(),
        host_id: instance.host_id.clone(),
        operation_id: task.entrypoint.operation_id.clone(),
        procedure_ref: task.procedure_ref.clone(),
        expected_duration_ms: terms.expected_duration_ms,
        yield_points: task.yield_points.clone(),
        load_profile,
        load,
        rank,
        affinity: instance
            .preferred_task_ids
            .iter()
            .any(|task_id| task_id == &task.id),
        promoted: false,
        value_milli: task.value_milli,
        last_duration_ms: task_state.and_then(|state| state.last_duration_ms),
        expected_runtime_ms: snapshot_expected_runtime(task, task_state),
        tie_breaker: deterministic_tie_breaker(context.seed, &task.id, &instance.instance_id),
        tie,
        // SS-2b: a business task's candidate ranks in the business tier; a manual request is not
        // judged. SS-2e (register §1.229): nor is a chain successor in its head's window whose
        // walked links include a business task (it rides with that chain, design §4.10); one
        // whose links are all maintenance tasks is a business decision of its own and is judged.
        business: task.is_benefit_judged(),
        judged: task.is_benefit_judged()
            && !chain.is_some_and(|walk| walk.business_link)
            && !benefit::manual_request(task),
        benefit: None,
        zero_tier: false,
        capped: None,
        chain_head: chain_head.map(|head| head.id.clone()),
        facts_fresh_until_unix_ms,
        activity_profile_id: terms.activity_profile_id.to_owned(),
        daily_limit: task.daily_limit(),
        window_iteration_limit: task.window_iteration_limit(),
        max_runtime_ms: task.max_runtime_ms(),
    })))
}

/// The task's instance override on `instance`, when it declares one.
fn instance_override<'a>(
    task: &'a TaskSpec,
    instance: &InstanceSnapshot,
) -> Option<&'a crate::InstanceTaskOverride> {
    task.instance_overrides
        .iter()
        .find(|candidate| candidate.instance_id == instance.instance_id)
}

/// What keeps the task from `instance` whatever is read there: the instance does not provide its
/// operation, or its instance override disables it.
fn pair_blocked(
    task: &TaskSpec,
    task_override: Option<&crate::InstanceTaskOverride>,
    instance: &InstanceSnapshot,
) -> Option<DecisionReason> {
    if !instance
        .capability_operation_ids
        .iter()
        .any(|operation| operation == &task.entrypoint.operation_id)
    {
        return Some(reason(
            PolicyCode::CapabilityMissing,
            format!(
                "instance '{}' does not provide operation '{}'",
                instance.instance_id, task.entrypoint.operation_id
            ),
        ));
    }
    task_override
        .and_then(|value| value.enabled.0)
        .is_some_and(|enabled| !enabled)
        .then(|| {
            reason(
                PolicyCode::InstanceOverrideDisabled,
                "the task is disabled by its instance override",
            )
        })
}

/// The load profile the task runs with on `instance`, its load on the instance's host and that
/// host.
fn placed_load<'a>(
    task: &TaskSpec,
    task_override: Option<&crate::InstanceTaskOverride>,
    instance: &InstanceSnapshot,
    context: &'a PlacementContext<'_>,
) -> PolicyEvaluationResult<(LoadProfile, ResourceLoad, &'a HostView)> {
    let load_profile = task_override
        .and_then(|value| value.load_profile.0.clone())
        .unwrap_or_else(|| task.load_profile.clone());
    let host = context
        .hosts
        .get(instance.host_id.as_str())
        .ok_or_else(|| {
            PolicyEvaluationError::invalid(format!(
                "instance '{}' references missing host '{}'",
                instance.instance_id, instance.host_id
            ))
        })?;
    let load = ResourceLoad::new(&load_profile, host.heavy_threshold_milli);
    Ok((load_profile, load, host))
}

/// The task's rank on `instance`, with its instance override's priority and strategic weight.
/// SS-2 (register §1.222): with a `chain_head`, the head's priority and strategic weight (the
/// head's instance override on `instance` applied) stand in for the task's own; every other term
/// stays the task's own.
#[allow(clippy::too_many_arguments)]
fn placed_rank(
    task: &TaskSpec,
    task_override: Option<&crate::InstanceTaskOverride>,
    task_state: Option<&TaskRuntimeSnapshot>,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'_>,
    load: ResourceLoad,
    host: &HostView,
    chain_head: Option<&TaskSpec>,
) -> PolicyEvaluationResult<TaskRank> {
    let (source, source_override) = match chain_head {
        Some(head) => (head, instance_override(head, instance)),
        None => (task, task_override),
    };
    let priority = source_override
        .and_then(|value| value.priority.0)
        .unwrap_or(source.priority);
    let task_weight = source_override
        .and_then(|value| value.strategic_weight_milli.0)
        .unwrap_or(source.strategic_weight_milli);
    rank_task(
        task,
        task_state,
        instance,
        context.profiles,
        context.pool_specs,
        context.pool_values,
        priority,
        task_weight,
        load,
        host,
        context.time,
    )
}

/// What the selection document said about one candidate, before any manual offset.
#[derive(Debug, Clone)]
enum CandidateScore {
    /// `known_until_unix_ms` is the last instant every document fact the score read stays
    /// known.
    Scored {
        score_milli: i64,
        known_until_unix_ms: Option<u64>,
    },
    /// A gate decided against the candidate, so it carries no score; names that gate.
    Unscored {
        gate_id: String,
        known_until_unix_ms: Option<u64>,
    },
    /// A gate or term met an input no reading can supply: the candidate is deferred with these
    /// reasons and no wake, and takes no part in ranking (Workflow #384, D2 S1). Workflow #522
    /// BOOK-B4a-2: `inputs` names those inputs, so what a run leaves in a reserved pool is known for
    /// what it is: missing while the pool's amount is unknown.
    InputUnknown {
        reasons: Vec<DecisionReason>,
        inputs: BTreeSet<String>,
    },
    /// Gates or terms met only unknown realistic keys: the candidate is deferred and takes no
    /// part in ranking; the fact refresh gives its reasons (Workflow #384, D2 S1, S4).
    RefreshNeeded(Vec<RefreshKey>),
}

/// How one scored candidate leaves the score stage, with the reason detail it records.
enum ScoreDisposition {
    Deferred {
        wake_unix_ms: u64,
        detail: String,
    },
    Promoted {
        detail: String,
    },
    /// It would have been deferred, but it has been eligible for at least the aging cap.
    AgingCap {
        aging_ms: u64,
        cap_ms: u64,
    },
    Neutral,
}

impl ScoreDisposition {
    const fn label(&self) -> &'static str {
        match self {
            Self::Deferred { .. } => "deferred",
            Self::Promoted { .. } | Self::AgingCap { .. } => "promoted",
            Self::Neutral => "none",
        }
    }
}

/// The utility term `value_milli * urgency_total_milli / cost_ms` of one candidate.
struct CandidateUtility {
    utility_milli: i64,
    /// `None` when the task declares no value.
    cost_ms: Option<u64>,
    urgency_total_milli: u64,
    /// A declared value whose cost is zero: the term is dropped and the candidate stays neutral.
    cost_unknown: bool,
}

fn candidate_utility(
    candidate: &PlacementCandidate,
    aging_ms_per_milli: Option<u32>,
) -> PolicyEvaluationResult<CandidateUtility> {
    let aging_urgency_milli = match aging_ms_per_milli {
        None => 0,
        Some(0) => {
            return Err(PolicyEvaluationError::invalid(
                "priority_selection aging_ms_per_milli must be at least 1",
            ));
        }
        Some(per_milli) => {
            (candidate.rank.aging_ms / u64::from(per_milli)).min(MAX_AGING_URGENCY_MILLI)
        }
    };
    let urgency_total_milli = u64::from(candidate.rank.urgency_milli) + aging_urgency_milli;
    let Some(value_milli) = candidate.value_milli else {
        return Ok(CandidateUtility {
            utility_milli: 0,
            cost_ms: None,
            urgency_total_milli,
            cost_unknown: false,
        });
    };
    // SCH-M ED-1 (D-15): E when the pair's snapshot carries one; otherwise, as before, the last
    // settled run's duration, else the declared value.
    let cost_ms = candidate.expected_runtime_ms.unwrap_or_else(|| {
        candidate
            .last_duration_ms
            .filter(|duration| *duration > 0)
            .unwrap_or(candidate.expected_duration_ms)
    });
    if cost_ms == 0 {
        return Ok(CandidateUtility {
            utility_milli: 0,
            cost_ms: Some(0),
            urgency_total_milli,
            cost_unknown: true,
        });
    }
    let overflow = || {
        PolicyEvaluationError::score_overflow(format!(
            "task '{}' utility overflowed",
            candidate.task_id
        ))
    };
    let urgency = i64::try_from(urgency_total_milli).map_err(|_| overflow())?;
    let cost = i64::try_from(cost_ms).map_err(|_| overflow())?;
    // Integer division truncates toward zero.
    let utility_milli = i64::from(value_milli)
        .checked_mul(urgency)
        .ok_or_else(overflow)?
        / cost;
    Ok(CandidateUtility {
        utility_milli,
        cost_ms: Some(cost_ms),
        urgency_total_milli,
        cost_unknown: false,
    })
}

#[derive(Clone, Copy)]
enum ThresholdSource {
    Absolute,
    Percentile { defer: u8, promote: u8 },
}

/// The thresholds one evaluation cycle applies to every scored candidate.
struct CycleThresholds {
    source: ThresholdSource,
    /// Absolute: deferred strictly below. Percentile: deferred at or below, because a
    /// nearest-rank percentile is the upper end of the bottom share it names; `None` for the
    /// 0th percentile, which bounds no candidate.
    defer_below_milli: Option<i64>,
    promote_above_milli: Option<i64>,
}

impl CycleThresholds {
    /// Percentiles apply to the effective scores of all of the cycle's Eligible candidates
    /// across instances; a cycle with fewer than three uses the absolute pair.
    fn new(selection: &PrioritySelection, effective: &[i64]) -> Self {
        match (
            selection.defer_below_percentile,
            selection.promote_above_percentile,
        ) {
            (Some(defer), Some(promote)) if effective.len() >= MIN_PERCENTILE_CANDIDATES => {
                let mut sorted = effective.to_vec();
                sorted.sort_unstable();
                Self {
                    source: ThresholdSource::Percentile { defer, promote },
                    defer_below_milli: nearest_rank(&sorted, defer),
                    promote_above_milli: nearest_rank(&sorted, promote),
                }
            }
            _ => Self {
                source: ThresholdSource::Absolute,
                defer_below_milli: Some(selection.defer_below_milli),
                promote_above_milli: Some(selection.promote_above_milli),
            },
        }
    }

    fn defer_detail(&self, effective_milli: i64) -> Option<String> {
        let threshold = self.defer_below_milli?;
        match self.source {
            ThresholdSource::Absolute if effective_milli < threshold => Some(format!(
                "effective score {effective_milli} is below defer_below_milli {threshold}"
            )),
            ThresholdSource::Percentile { defer, .. } if effective_milli <= threshold => {
                Some(format!(
                    "effective score {effective_milli} is at or below the {defer}th-percentile threshold {threshold}"
                ))
            }
            _ => None,
        }
    }

    fn promote_detail(&self, effective_milli: i64) -> Option<String> {
        let threshold = self.promote_above_milli?;
        if effective_milli <= threshold {
            return None;
        }
        Some(match self.source {
            ThresholdSource::Absolute => format!(
                "effective score {effective_milli} is above promote_above_milli {threshold}"
            ),
            ThresholdSource::Percentile { promote, .. } => format!(
                "effective score {effective_milli} is above the {promote}th-percentile threshold {threshold}"
            ),
        })
    }

    fn reason_fields(&self) -> String {
        let source = match self.source {
            ThresholdSource::Absolute => "absolute",
            ThresholdSource::Percentile { .. } => "percentile",
        };
        format!(
            " threshold_source={source} defer_below={} promote_above={}",
            optional_milli(self.defer_below_milli),
            optional_milli(self.promote_above_milli)
        )
    }
}

/// Nearest-rank percentile: the smallest value with at least `percentile` percent of the
/// sorted values at or below it. The 0th percentile has no rank.
fn nearest_rank(sorted: &[i64], percentile: u8) -> Option<i64> {
    let rank = usize::from(percentile)
        .saturating_mul(sorted.len())
        .div_ceil(100);
    rank.checked_sub(1)
        .and_then(|index| sorted.get(index))
        .copied()
}

fn optional_milli(value: Option<i64>) -> String {
    value.map_or_else(|| "none".to_owned(), |value| value.to_string())
}

/// One candidate between computing its effective score and applying the cycle thresholds.
struct StagedCandidate {
    candidate: PlacementCandidate,
    score_milli: Option<i64>,
    unknown_rule: Option<String>,
    offset_milli: i64,
    utility: CandidateUtility,
    /// score + utility + offset: the cycle thresholds are computed from it.
    base_milli: i64,
    effective_milli: i64,
    target: TargetEffect,
    /// SS-1: the base term without an active v2 policy (Alice's ruling 100).
    base: Option<crate::resource_targets::ResourceTerm>,
    /// Workflow #455 G-R2s round 2: the instance's target record is left out for this candidate
    /// (its game's root cannot be composed), and why: it reads its instance resolved without a
    /// record. Workflow #455 G-R2x (register §1.499): a task's irreversible mark leaves nothing
    /// out any more.
    left_out: Option<LeftOutWhy>,
}

/// Workflow #455 G-R2s round 2: why a candidate's instance's target record is left out for it.
/// G-R2x (register §1.499) withdrew the other why, the task's irreversible mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeftOutWhy {
    /// Round 2: the Runtime cannot compose its game's root ([`LeftOutFacts::targets_void`]).
    RootUncomposed,
}

impl LeftOutWhy {
    /// The candidate's one reason that says so.
    fn reason(self) -> DecisionReason {
        match self {
            Self::RootUncomposed => uncomposed_left_out_reason(),
        }
    }
}

/// The score stage between the predicate gate and ranking. Predicate outcomes are never
/// revisited here: only candidates that already passed trigger, feedback stop, cooldown and
/// placement are scored. Without a selection document, without a declared value, without
/// offsets, without a resource target policy and without a pool valuation it is a no-op.
///
/// SS-1 (Alice's ruling 100): a pool valuation weighs every producing candidate of every
/// instance; a resource target only adds its shortfall on top.
///
/// Workflow #384 D2-S4: with `refreshing`, a candidate whose document read unknown realistic
/// keys only is deferred and returned as affected, for the fact refresh to give its reasons;
/// without it, it is deferred under `fact_refresh_unbound` (D2-S1).
///
/// Workflow #411 B16 part 2: a catalog whose tasks declare `reserves` runs the stage too; the
/// document reads each reserve's fields, and the reserve gate holds the ranked candidates last
/// (`apply_reserves`).
///
/// SS-6 (register §1.218): the third item holds, by work index, the spend values of every
/// candidate the stage keeps that has any: its reserves' allowances, read from the reserve
/// gate's own views and pending consumption, and its goals' gaps; a selected dispatch hands them
/// its run. #506 S3 (register §1.565): and, for every candidate the stage keeps of a task that opts
/// in, whether anything of the evaluation bounds what its dispatch may spend, from the one answer
/// that decides whether it carries spend values ([`spend_bounded::spend_bounds`]); a selected
/// dispatch hands it its run as `spend_bounded`.
///
/// SS-2h (register §1.289): the benefit gate reads and updates the capped episodes `memory`;
/// SCHED-C1d (register §1.299): an episode is kept by its pool's consumers, not by the catalog
/// generation.
///
/// #455 RR3e (register §1.560): the gate is given, for each judged candidate, the pools on which
/// a goal that covers it waits for a reading the production told under the goal's gap left
/// unread, and a candidate it holds as not positive asks the fact refresh for them. #455 RR3e
/// ruling 2: the gate adds to `waits` the readings, by instance and key, that each candidate it
/// holds waits for (a reading its unknown net benefit needs, or one of those pools); fix round 1
/// (ruling 4): so do the pools' lines and the reserve gate for a list whose pool the runs left
/// unread.
///
/// #455 RR4b-2 (register §1.562): `taken` is given, for each instance whose needs were stacked,
/// its set and what its goals' resolution gave each `goal_records_need` (its numbers and the tasks
/// whose term carried it), as resolved here for the candidates; nothing more is computed for it.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn apply_priority_selection(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    context: &PlacementContext<'_>,
    candidates: Vec<PlacementCandidate>,
    work: &mut [TaskWork],
    target_policies: &BTreeMap<String, InstanceTargetPolicy>,
    refreshing: bool,
    memory: &mut CappedMemory,
    waits: &mut ListWaits,
    taken: &mut crate::EvaluatedNeeds,
) -> PolicyEvaluationResult<(
    Vec<PlacementCandidate>,
    Vec<AffectedCandidate>,
    CandidateSpends,
)> {
    let time = context.time;
    let policy = catalog.selection_policy();
    // The utility fields join the `score_computed` detail only once the catalog can score or
    // value a task, so an offset-only evaluation keeps its detail byte for byte.
    let utility_fields = policy.is_some()
        || catalog
            .catalog()
            .tasks
            .tasks
            .iter()
            .any(|task| task.value_milli.is_some());
    let reserves_declared = catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .any(|task| task.reserves.is_some());
    // SS-1 (Alice's ruling 100): a pool's declared valuation weighs its producing tasks on every
    // instance, with or without a resource target policy.
    let valuation_declared = catalog
        .catalog()
        .pools
        .pools
        .iter()
        .any(|pool| pool.declared_valuation().is_some());
    if !utility_fields
        && facts.priority_offsets.is_empty()
        && target_policies.is_empty()
        && !reserves_declared
        && !valuation_declared
    {
        // SS-2b: the benefit gate still judges a marked candidate; with no valued pool its
        // weights are the pools' (absent) valuations, so it touches no known value. A catalog
        // without a mark passes it untouched. Workflow #522 BOOK-B4b-3: no task here declares a
        // reserve, so none holds what the gate would let through once a pool is read.
        let mut affected = Vec::new();
        let ranked = benefit::gate(
            context,
            facts,
            candidates,
            work,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            refreshing,
            &mut affected,
            memory,
            waits,
            &|_: &PlacementCandidate| Ok(true),
        )?;
        // #455 SL3 (register §1.559, as corrected on 11-29): no spend values here, a line in
        // effect or not: the line's turns are a term only among other terms, and with no reserve
        // and no valued pool there is none; a run is one turn, counted by the amount's reading.
        // #506 S3 (register §1.565): whether anything bounds the spending of a candidate of a task
        // that opts in is still answered, by the one function the spend values read; of its list
        // only a line in effect and a pool whose valuation is the pending marker can hold here (no
        // reserve, no declared valuation, no goal record). Fix round 1 (ruling 4): nothing for a
        // task that does not opt in.
        let mut spends = CandidateSpends::default();
        for candidate in &ranked {
            let Some((_, task)) = context.tasks.get(candidate.task_id.as_str()) else {
                continue;
            };
            if !spend_bounded::opts_in(task) {
                continue;
            }
            let bounds = spend_bounded::spend_bounds(
                task,
                &candidate.instance_id,
                facts,
                context,
                None,
                |_| None,
                None,
            );
            if let Some(bounded) = bounds.bounded() {
                spends.bounded.insert(candidate.work_index, bounded);
            }
        }
        return Ok((ranked, affected, spends));
    }
    // Each instance's stored policy is resolved once: every target's pool and named tasks
    // against the catalog, its inventory in the time-validity projected facts; with a valued
    // pool, every other instance too, for its base terms alone.
    let no_policy = InstanceTargetPolicy::default();
    let mut instance_targets = BTreeMap::new();
    let unstored = facts
        .instances
        .iter()
        .filter(|instance| {
            valuation_declared && !target_policies.contains_key(&instance.instance_id)
        })
        .map(|instance| (&instance.instance_id, &no_policy));
    for (instance_id, target_policy) in target_policies.iter().chain(unstored) {
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == *instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "resource target policy names unknown instance '{instance_id}'"
                ))
            })?;
        let resolved = crate::resource_targets::resolve_instance_targets(
            catalog,
            facts,
            context.pool_values.given(),
            context.pool_values.produced(),
            instance,
            target_policy,
            time,
        )
        .map_err(PolicyEvaluationError::invalid)?;
        instance_targets.insert(instance_id.as_str(), resolved);
    }
    // #455 RR4b-2 (register §1.562): what each instance's stacked needs gave, handed out as the
    // resolution above computed it.
    for (instance_id, target_policy) in target_policies {
        let Some(stacked) = target_policy.needs.as_deref() else {
            continue;
        };
        let goals = instance_targets
            .get(instance_id.as_str())
            .map(crate::resource_targets::InstanceTargets::taken_needs)
            .unwrap_or_default()
            .to_vec();
        taken.give(
            instance_id,
            crate::InstanceNeedsTaken {
                set: stacked.needs.clone(),
                goals,
            },
        );
    }
    // Workflow #455 G-R2s round 2 (register §1.369; `contracts/resource-targets.md`, "A game
    // whose root cannot be composed"): every candidate of an instance whose game's root the
    // Runtime cannot compose ([`LeftOutFacts::targets_void`]), on an instance that holds a target
    // record, reads its instance resolved once more as without the record (its server- or
    // game-scoped note kept), so every number of it is the one of an instance without a record;
    // the record's own resolution, which every other candidate reads, is left as it is. Workflow
    // #455 G-R2x (register §1.499): the task's irreversible mark (`irreversible_reach`) is read
    // no more; such a candidate reads the record's own resolution as every candidate does.
    let mut left_out = BTreeMap::<usize, LeftOutWhy>::new();
    let mut unrecorded = BTreeMap::<&str, crate::resource_targets::InstanceTargets>::new();
    for candidate in &candidates {
        let Some(recorded) = target_policies
            .get(&candidate.instance_id)
            .filter(|recorded| recorded.state.is_some())
        else {
            continue;
        };
        let why = if context.left_out.targets_void(&candidate.instance_id) {
            LeftOutWhy::RootUncomposed
        } else {
            continue;
        };
        left_out.insert(candidate.work_index, why);
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == candidate.instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "a candidate names the unknown instance '{}'",
                    candidate.instance_id
                ))
            })?;
        if unrecorded.contains_key(instance.instance_id.as_str()) {
            continue;
        }
        // Workflow #455 RR3: the needs computed from its records are goals in effect too, and are
        // left out with the record.
        let without_record = InstanceTargetPolicy {
            state: None,
            ignored: recorded.ignored,
            needs: None,
        };
        let resolved = crate::resource_targets::resolve_instance_targets(
            catalog,
            facts,
            context.pool_values.given(),
            context.pool_values.produced(),
            instance,
            &without_record,
            time,
        )
        .map_err(PolicyEvaluationError::invalid)?;
        unrecorded.insert(instance.instance_id.as_str(), resolved);
    }
    // The resolution a candidate reads: its instance's, or, left out, its instance's without
    // the record.
    let targets_for = |work_index: usize, instance_id: &str| {
        if left_out.contains_key(&work_index) {
            unrecorded.get(instance_id)
        } else {
            instance_targets.get(instance_id)
        }
    };
    let selection = catalog.catalog().tasks.priority_selection;
    let aging_ms_per_milli = selection.and_then(|selection| selection.aging_ms_per_milli);
    // Workflow #411 B16 part 2: each candidate's reserves, by work index.
    let reserves = if reserves_declared {
        reserve_views(catalog, context, &candidates)?
    } else {
        BTreeMap::new()
    };
    let scores = match policy {
        Some(policy) => score_candidates(
            policy,
            facts,
            time,
            &candidates,
            &reserves,
            context.left_out,
            context.pool_values.given(),
        )?,
        None => vec![None; candidates.len()],
    };
    let mut ranked = Vec::with_capacity(candidates.len());
    let mut staged = Vec::with_capacity(candidates.len());
    let mut affected = Vec::new();
    // SS-2b: the effective weight of each pool a judged candidate's resource term weighs, by work
    // index, for its net benefit; #455 B1 (register §1.518): with the step its term divides by.
    let mut weights =
        BTreeMap::<usize, BTreeMap<String, crate::resource_targets::PoolWeight>>::new();
    for (mut candidate, score) in candidates.into_iter().zip(scores) {
        let (score_milli, unknown_rule, known_until_unix_ms) = match score {
            None => (None, None, None),
            Some(CandidateScore::Scored {
                score_milli,
                known_until_unix_ms,
            }) => (Some(score_milli), None, known_until_unix_ms),
            Some(CandidateScore::Unscored {
                gate_id,
                known_until_unix_ms,
            }) => (None, Some(gate_id), known_until_unix_ms),
            // An unknown input of the document defers only this candidate, with no wake: it is
            // evaluated again when its facts, the catalog or the configuration change, and it
            // takes no part in ranking (D2 S1; model §3.3, §3.7 rows 1-2).
            Some(CandidateScore::InputUnknown { reasons, inputs }) => {
                let task_work = &mut work[candidate.work_index];
                task_work.state = SchedulingDecisionState::Deferred;
                task_work.reasons.extend(reasons);
                // Workflow #522 BOOK-B4a-2 (ruling 2): where the resource books are in use, a
                // candidate whose document reads what its run leaves in a pool of unknown amount asks
                // for the pool's reading.
                if refreshing {
                    let unknown = reserves
                        .get(&candidate.work_index)
                        .into_iter()
                        .flatten()
                        .filter(|view| view.misses_any(&inputs))
                        .map(|view| view.pool_id.as_str());
                    affected.extend(asking_for_pools(context, &candidate, task_work, unknown));
                }
                continue;
            }
            // Unknown realistic keys only: the fact refresh gives the reasons (D2-S4; model
            // §3.7 rows 2-6), with the rank this candidate lends the reader; without it, no reader
            // is bound (D2-S1).
            Some(CandidateScore::RefreshNeeded(keys)) => {
                let task_work = &mut work[candidate.work_index];
                task_work.state = SchedulingDecisionState::Deferred;
                if refreshing {
                    affected.push(AffectedCandidate {
                        work_index: candidate.work_index,
                        instance_id: candidate.instance_id.clone(),
                        rank: offset_rank(
                            &candidate.rank,
                            facts,
                            &candidate.task_id,
                            &candidate.instance_id,
                        ),
                        keys,
                        predicate: false,
                        held_not_positive: false,
                    });
                } else {
                    task_work.reasons.extend(keys.iter().map(|key| {
                        fact_refresh::unbound_reason(&candidate.instance_id, key, None)
                    }));
                }
                continue;
            }
        };
        // Every document fact the score read bounds the candidate's freshness, and the
        // evaluation wakes when the first of them lapses, as for an applied resource target
        // (D2 S1; model §3.8).
        if let Some(known_until) = known_until_unix_ms {
            candidate.facts_fresh_until_unix_ms =
                min_wake(candidate.facts_fresh_until_unix_ms, Some(known_until));
            if let Some(wake) = known_until
                .checked_add(1)
                .filter(|wake| *wake > time.unix_ms)
            {
                let task_work = &mut work[candidate.work_index];
                task_work.next_wake_unix_ms = min_wake(task_work.next_wake_unix_ms, Some(wake));
            }
        }
        // G-R2s: a left-out candidate reads its instance as without the record.
        let left = left_out.get(&candidate.work_index).copied();
        let targets = targets_for(candidate.work_index, candidate.instance_id.as_str());
        let target = targets.map_or(TargetEffect::None, |targets| {
            targets.effect(&candidate.task_id)
        });
        // SS-1: without an active v2 policy the base term still weighs the candidate; a v1
        // target's score, if any, is its goal's part on top.
        let base = targets
            .and_then(|targets| targets.base_term(&candidate.task_id))
            .cloned();
        let offset = effective_priority_offset(facts, &candidate.task_id, &candidate.instance_id);
        // Under an active v2 policy a candidate enters the stage when its resource term is
        // positive or an override covering it is effective (Workflow #335 S2b); on any other
        // instance, when its base term is positive (SS-1).
        if policy.is_none()
            && offset.is_none()
            && candidate.value_milli.is_none()
            && target.applied().is_none()
            && !target
                .resources()
                .or(base.as_ref())
                .is_some_and(crate::resource_targets::ResourceTerm::takes_part)
        {
            // Released untouched: its rank record keeps `stage: None`.
            let task_work = &mut work[candidate.work_index];
            if let Some(targets) = targets {
                task_work.reasons.extend(targets.reasons(&target, None, 0));
            }
            if let Some(why) = left {
                task_work.reasons.push(why.reason());
            }
            if let Some(base) = &base {
                task_work.reasons.extend(base.reasons(None, 0));
            }
            if let Some(resources) = target.resources().or(base.as_ref()) {
                if candidate.judged {
                    weights.insert(candidate.work_index, resources.pool_weights());
                }
                task_work
                    .record
                    .as_mut()
                    .ok_or_else(|| {
                        PolicyEvaluationError::invalid(format!(
                            "task '{}' reached the score stage without a rank record",
                            candidate.task_id
                        ))
                    })?
                    .resources = Some(ResourceRecord::new(resources));
            }
            ranked.push(candidate);
            continue;
        }
        let offset_milli = i64::from(offset.unwrap_or(0));
        let utility = candidate_utility(&candidate, aging_ms_per_milli)?;
        let overflow = || {
            PolicyEvaluationError::overflow(format!(
                "task '{}' effective score overflowed",
                candidate.task_id
            ))
        };
        let base_milli = score_milli
            .unwrap_or(0)
            .checked_add(utility.utility_milli)
            .and_then(|sum| sum.checked_add(offset_milli))
            .ok_or_else(overflow)?;
        // Adjust adds the task target score to the base; override replaces the selection
        // score and the manual offset with it and keeps the utility term. A v2 resource term
        // is added to the base, or under an effective override to the utility term and, unless
        // the override supersedes it, the manual offset.
        let effective_milli = match target.applied() {
            None => match target.resources() {
                None => base_milli,
                Some(resources) => {
                    let term_milli = i64::try_from(resources.term_milli).map_err(|_| overflow())?;
                    match &resources.override_target {
                        None => base_milli.checked_add(term_milli),
                        Some((_, ManualOffset::Keep)) => utility
                            .utility_milli
                            .checked_add(term_milli)
                            .and_then(|sum| sum.checked_add(offset_milli)),
                        Some((_, ManualOffset::Supersede)) => {
                            utility.utility_milli.checked_add(term_milli)
                        }
                    }
                    .ok_or_else(overflow)?
                }
            },
            Some(applied) => {
                let task_target_milli =
                    i64::try_from(applied.task_target_milli).map_err(|_| overflow())?;
                match applied.mode {
                    TargetMode::Adjust => base_milli.checked_add(task_target_milli),
                    TargetMode::Override => utility.utility_milli.checked_add(task_target_milli),
                }
                .ok_or_else(overflow)?
            }
        };
        // SS-1: the base term is added whatever the stored policy did above (an active v2
        // policy's term already holds it, and then there is none here).
        let effective_milli = match &base {
            None => effective_milli,
            Some(base) => effective_milli
                .checked_add(i64::try_from(base.term_milli).map_err(|_| overflow())?)
                .ok_or_else(overflow)?,
        };
        staged.push(StagedCandidate {
            candidate,
            score_milli,
            unknown_rule,
            offset_milli,
            utility,
            base_milli,
            effective_milli,
            target,
            base,
            left_out: left,
        });
    }
    let thresholds = selection.map(|selection| {
        let base = staged
            .iter()
            .map(|staged| staged.base_milli)
            .collect::<Vec<_>>();
        (selection, CycleThresholds::new(&selection, &base))
    });
    for StagedCandidate {
        mut candidate,
        score_milli,
        unknown_rule,
        offset_milli,
        utility,
        base_milli: _,
        effective_milli,
        target,
        base,
        left_out: left,
    } in staged
    {
        candidate.rank.total_score = candidate
            .rank
            .total_score
            .saturating_add(effective_milli.saturating_mul(1_000));
        candidate.rank.effective_milli = effective_milli;
        let applied = target.applied();
        // An active v2 policy's term, or else the base term alone (SS-1).
        let resources = target.resources().or(base.as_ref());
        if let Some(resources) = resources.filter(|_| candidate.judged) {
            weights.insert(candidate.work_index, resources.pool_weights());
        }
        let overridden = applied.is_some_and(|applied| applied.mode == TargetMode::Override)
            || resources.is_some_and(|resources| resources.override_target.is_some());
        // An unknown verdict or cost never defers or promotes; only a scored one meets the
        // thresholds. An applied override is never deferred or promoted either.
        let disposition = match (&thresholds, score_milli) {
            _ if overridden => ScoreDisposition::Neutral,
            (Some((selection, thresholds)), Some(_)) if !utility.cost_unknown => {
                if let Some(detail) = thresholds.defer_detail(effective_milli) {
                    match selection.defer_aging_cap_ms {
                        Some(cap_ms) if candidate.rank.aging_ms >= cap_ms => {
                            ScoreDisposition::AgingCap {
                                aging_ms: candidate.rank.aging_ms,
                                cap_ms,
                            }
                        }
                        _ => ScoreDisposition::Deferred {
                            wake_unix_ms: time
                                .unix_ms
                                .checked_add(selection.defer_for_ms)
                                .ok_or_else(|| {
                                    PolicyEvaluationError::overflow(
                                        "score deferral wake overflowed",
                                    )
                                })?,
                            detail,
                        },
                    }
                } else if let Some(detail) = thresholds.promote_detail(effective_milli) {
                    ScoreDisposition::Promoted { detail }
                } else {
                    ScoreDisposition::Neutral
                }
            }
            _ => ScoreDisposition::Neutral,
        };
        let mut detail = format!(
            "score={} offset={offset_milli} effective={effective_milli} disposition={}",
            score_milli.map_or_else(|| "none".to_owned(), |score| score.to_string()),
            disposition.label()
        );
        if utility_fields {
            detail.push_str(&format!(
                " utility={} cost_ms={} urgency_total={}",
                utility.utility_milli,
                utility
                    .cost_ms
                    .map_or_else(|| "-".to_owned(), |cost| cost.to_string()),
                utility.urgency_total_milli
            ));
        }
        if let Some((_, thresholds)) = &thresholds {
            detail.push_str(&thresholds.reason_fields());
        }
        if let Some(applied) = applied {
            detail.push_str(&format!(
                " target={}:{}:{}",
                applied.id,
                crate::resource_targets::mode_name(applied.mode),
                applied.task_target_milli
            ));
        }
        if let Some(resources) = resources {
            detail.push_str(&format!(" resources={}", resources.term_milli));
            if let Some((id, manual_offset)) = &resources.override_target {
                detail.push_str(&format!(
                    " override={id}:{}",
                    crate::resource_targets::manual_offset_name(*manual_offset)
                ));
            }
        }
        let task_work = &mut work[candidate.work_index];
        task_work.rank = Some(candidate.rank.clone());
        let record = task_work.record.as_mut().ok_or_else(|| {
            PolicyEvaluationError::invalid(format!(
                "task '{}' reached the score stage without a rank record",
                candidate.task_id
            ))
        })?;
        record.stage = Some(StageRecord {
            score: score_milli,
            utility: utility.utility_milli,
            offset: offset_milli,
            target: applied
                .map(|applied| (applied.id.clone(), applied.mode, applied.task_target_milli)),
            superseded: overridden,
        });
        // A candidate a v1 target applies to keeps its v1 record (`target=<s>`); its base term
        // shows in `effective`, `score_computed` and `resource_weights` (SS-1).
        record.resources = resources
            .filter(|_| applied.is_none())
            .map(ResourceRecord::new);
        record.promoted = matches!(
            disposition,
            ScoreDisposition::Promoted { .. } | ScoreDisposition::AgingCap { .. }
        );
        task_work
            .reasons
            .push(reason(PolicyCode::ScoreComputed, detail));
        if let Some(rule) = unknown_rule {
            task_work.reasons.push(reason_with(
                Outcome::new(PolicyCode::ScoreUnknown).rule_id(rule),
                match applied.map(|applied| applied.mode) {
                    Some(TargetMode::Adjust) => {
                        "the selection document could not score this candidate; the utility term, the manual offset and the applied resource target apply"
                    }
                    Some(TargetMode::Override) => {
                        "the selection document could not score this candidate; the utility term and the applied resource target apply, the manual offset is superseded"
                    }
                    None if utility.cost_ms.is_some() => {
                        "the selection document could not score this candidate; only the utility term and the manual offset apply"
                    }
                    None => {
                        "the selection document could not score this candidate; only the manual offset applies"
                    }
                },
            ));
        }
        if utility.cost_unknown {
            task_work.reasons.push(reason(
                PolicyCode::ScoreCostUnknown,
                "neither the last run duration nor the declared expected duration is above zero; the utility term is dropped",
            ));
        }
        if let Some(targets) = targets_for(candidate.work_index, candidate.instance_id.as_str()) {
            task_work
                .reasons
                .extend(targets.reasons(&target, score_milli, offset_milli));
        }
        if let Some(why) = left {
            task_work.reasons.push(why.reason());
        }
        if let Some(base) = &base {
            task_work
                .reasons
                .extend(base.reasons(score_milli, offset_milli));
        }
        // An applied target is only as fresh as its inventory observation and its policy, and
        // the evaluation wakes when either lapses (RT17).
        if let Some(applied) = applied {
            candidate.facts_fresh_until_unix_ms = min_wake(
                min_wake(
                    candidate.facts_fresh_until_unix_ms,
                    applied.inventory_expires_at_unix_ms,
                ),
                Some(applied.valid_until_unix_ms),
            );
            for lapse in [
                applied.inventory_expires_at_unix_ms,
                Some(applied.valid_until_unix_ms),
            ]
            .into_iter()
            .flatten()
            {
                let wake = lapse.checked_add(1).ok_or_else(|| {
                    PolicyEvaluationError::overflow("resource target wake overflowed")
                })?;
                if wake > time.unix_ms {
                    task_work.next_wake_unix_ms = min_wake(task_work.next_wake_unix_ms, Some(wake));
                }
            }
        }
        // A candidate a v2 policy moves is only as fresh as the policy and every inventory
        // observation behind a shortfall weighing it, and wakes when one lapses. A base term
        // alone bounds nothing: the valuation is part of the catalog.
        if let Some(resources) = resources.filter(|resources| resources.takes_part()) {
            for lapse in resources
                .inventory_expiries
                .iter()
                .copied()
                .chain(resources.valid_until_unix_ms)
            {
                candidate.facts_fresh_until_unix_ms =
                    min_wake(candidate.facts_fresh_until_unix_ms, Some(lapse));
                let wake = lapse.checked_add(1).ok_or_else(|| {
                    PolicyEvaluationError::overflow("resource target wake overflowed")
                })?;
                if wake > time.unix_ms {
                    task_work.next_wake_unix_ms = min_wake(task_work.next_wake_unix_ms, Some(wake));
                }
            }
        }
        match disposition {
            ScoreDisposition::Deferred {
                wake_unix_ms,
                detail,
            } => {
                task_work.state = SchedulingDecisionState::Deferred;
                task_work.reasons.push(reason(
                    PolicyCode::ScoreDeferred,
                    format!("{detail}; reevaluation at {wake_unix_ms}"),
                ));
                task_work.next_wake_unix_ms =
                    min_wake(task_work.next_wake_unix_ms, Some(wake_unix_ms));
            }
            ScoreDisposition::Promoted { detail } => {
                candidate.promoted = true;
                task_work
                    .reasons
                    .push(reason(PolicyCode::ScorePromoted, detail));
                ranked.push(candidate);
            }
            ScoreDisposition::AgingCap { aging_ms, cap_ms } => {
                candidate.promoted = true;
                task_work.reasons.push(reason(
                    PolicyCode::ScoreAgingCap,
                    format!("aging_ms={aging_ms} cap_ms={cap_ms}"),
                ));
                ranked.push(candidate);
            }
            ScoreDisposition::Neutral => ranked.push(candidate),
        }
    }
    // #455 RR3e ruling 1 (register §1.560): by work index, the pools on which a goal that covers a
    // judged candidate waits for a reading because the production told under its gap left the pool
    // unread ([`produced_unread`]); the gate asks for their readings for a candidate it holds as not
    // positive. Empty while no pool is so unread.
    let unread_produced = context.pool_values.produced();
    let unread_goals = if unread_produced.is_empty() {
        BTreeMap::new()
    } else {
        ranked
            .iter()
            .filter(|candidate| candidate.judged)
            .filter_map(|candidate| {
                let (_, task) = context.tasks.get(candidate.task_id.as_str())?;
                let pools = targets_for(candidate.work_index, candidate.instance_id.as_str())?
                    .unread_goal_pools(task, unread_produced, context.pool_specs);
                (!pools.is_empty()).then_some((candidate.work_index, pools))
            })
            .collect::<BTreeMap<_, _>>()
    };
    // Workflow #522 BOOK-B4a-2 fix round 1: the pools whose key's row stopped, and of them those a
    // goal in force covers a candidate's task on. Nothing is stopped without a book.
    let stopped = stopped_pools(context, facts);
    let waiting = |candidate: &PlacementCandidate, task: &TaskSpec| {
        targets_for(candidate.work_index, candidate.instance_id.as_str())
            .map(|targets| targets.unread_goal_pools(task, &stopped, context.pool_specs))
            .unwrap_or_default()
    };
    // BOOK-B4a-3: by work index, those whose gap bounds a judged candidate's turns, for one its
    // capped round passed for them.
    let stopped_goals = if stopped.is_empty() {
        BTreeMap::new()
    } else {
        let pools = &catalog.catalog().pools.pools;
        ranked
            .iter()
            .filter(|candidate| candidate.judged)
            .filter_map(|candidate| {
                let (_, task) = context.tasks.get(candidate.task_id.as_str())?;
                let mut bounding = waiting(candidate, task);
                bounding.retain(|pool_id| {
                    crate::resource_targets::gap_bounds_turns(task, pools, pool_id)
                });
                (!bounding.is_empty()).then_some((candidate.work_index, bounding))
            })
            .collect::<BTreeMap<_, _>>()
    };
    // Workflow #522 BOOK-B4b-3: whether a candidate the gate holds, and what its pools' covering rows
    // hold would let through, would pass its own reserves once they are read; asked for such a
    // candidate alone.
    let reserves_would_pass = |candidate: &PlacementCandidate| -> PolicyEvaluationResult<bool> {
        let Some(views) = reserves.get(&candidate.work_index) else {
            return Ok(true);
        };
        crate::resource_targets::passes_once_read(
            &crate::resource_targets::ReserveCandidate {
                task: catalog_task(catalog, &candidate.task_id)?,
                instance_id: candidate.instance_id.as_str(),
                effective_milli: candidate.rank.effective_milli,
                views: Some(views.as_slice()),
            },
            &reserve_unshown(catalog, facts, context, &reserves)?,
            context.amounts,
        )
    };
    // SS-2b (register §1.225): a judged candidate whose net benefit is unknown or not positive
    // takes no part in the allocation, so it holds no reserve room from another candidate.
    let mut ranked = benefit::gate(
        context,
        facts,
        ranked,
        work,
        &weights,
        &unread_goals,
        &stopped_goals,
        refreshing,
        &mut affected,
        memory,
        waits,
        &reserves_would_pass,
    )?;
    // LF-1 (register §1.509): the consumed pools whose lines take part in each judged candidate's
    // spend values, read once the capped order has given its blocks.
    let lines = spend_lines(catalog, facts, context, &ranked)?;
    // Workflow #522 BOOK-B4a-2 fix round 1: a candidate a goal's gap would bound the turns of waits
    // for the goal's pool while its key's row is stopped, before the reserve gate, so it takes no
    // room there from another candidate.
    if !stopped.is_empty() {
        ranked = hold_unbounded_turns(
            catalog,
            facts,
            context,
            ranked,
            work,
            (&reserves, &lines),
            waiting,
            refreshing.then_some(&mut affected),
        )?;
    }
    // The consumption the reserved pools' readings do not show yet: the gate's step 3 and, SS-6,
    // the allowances read the same entries (LF-1: a pool whose lines take part takes the lines'
    // gate's own reading instead).
    let unshown = if reserves_declared {
        reserve_unshown(catalog, facts, context, &reserves)?
    } else {
        crate::resource_targets::ReserveUnshown::default()
    };
    if reserves_declared {
        ranked = apply_reserves(
            catalog,
            context,
            ranked,
            work,
            &reserves,
            &unshown,
            waits,
            refreshing.then_some(&mut affected),
        )?;
    }
    // SS-6: the spend values of the candidates the gate admitted, from the same reserve views and
    // pending consumption (the gate's own available amount, at the same instant) and each
    // instance's resolved goals; LF-1: and the lines of the pools they consume; #455 SL3 (register
    // §1.559): and the lines in effect on the pools whose spending a line governs.
    let line_views = line_allowances(catalog, facts, context, &ranked)?;
    let mut spends = CandidateSpends::default();
    for candidate in &ranked {
        let task = catalog_task(catalog, &candidate.task_id)?;
        // G-R2s: a left-out candidate's gaps are those of an instance without a record.
        let targets = targets_for(candidate.work_index, candidate.instance_id.as_str());
        let candidate_lines = lines.get(&candidate.work_index);
        let candidate_line_views = line_views.get(&candidate.work_index).map(Vec::as_slice);
        // SCHED-C1f1: the views hold the candidate's consumption in effect on its instance, which
        // `run_cap` reads as one run's amount.
        let views = reserves.get(&candidate.work_index).map(Vec::as_slice);
        let line_view = |pool_id: &str| {
            candidate_lines
                .and_then(|taking_part| taking_part.iter().find(|(id, _)| *id == pool_id))
                .map(|(_, view)| *view)
        };
        // #506 S3 (register §1.565): one answer says whether the dispatch carries spend values
        // and, for a task that opts in, whether anything of the evaluation bounds what it may
        // spend; fix round 1 (ruling 2): a candidate whose goals were left out is in doubt.
        let mut bounds = spend_bounded::spend_bounds(
            task,
            &candidate.instance_id,
            facts,
            context,
            views,
            line_view,
            targets,
        );
        if left_out.contains_key(&candidate.work_index) {
            bounds = bounds.goals_left_out();
        }
        if let Some(bounded) = bounds.bounded() {
            spends.bounded.insert(candidate.work_index, bounded);
        }
        if !bounds.carries_spend_values() {
            continue;
        }
        let spend = crate::resource_targets::spend_values_with_lines(
            task,
            views,
            line_view,
            |pool_id| line_allowance_of(candidate_line_views, pool_id),
            |pool_id| {
                crate::resource_targets::pending_total(
                    unshown.of(crate::resource_targets::reserve_view(views, pool_id)),
                    &candidate.instance_id,
                    pool_id,
                    &task.id,
                )
            },
            &catalog.catalog().pools.pools,
            |pool_id| targets.and_then(|targets| targets.goal_gap(task, pool_id)),
        );
        if !spend.is_empty() {
            spends.values.insert(candidate.work_index, spend);
        }
    }
    Ok((ranked, affected, spends))
}

/// What the score stage hands the selection of each candidate it keeps (SS-6, register §1.218;
/// #506 S3, register §1.565).
#[derive(Debug, Default)]
struct CandidateSpends {
    /// SS-6: by work index, the spend values of every candidate that has any.
    values: BTreeMap<usize, crate::resource_targets::SpendValues>,
    /// #506 S3: by work index, for every candidate of a task that opts in, whether anything of the
    /// evaluation bounds what its dispatch may spend ([`spend_bounded::SpendBounds::bounded`]).
    bounded: BTreeMap<usize, bool>,
}

impl CandidateSpends {
    /// #506 S3: `spend_bounded` of the candidate `work_index` of a task that opts in; true for one
    /// the stage did not answer for, since only a `false` lets a run spend without a bound.
    fn bounded(&self, work_index: usize) -> bool {
        self.bounded.get(&work_index).copied().unwrap_or(true)
    }
}

/// Workflow #522 BOOK-B4a-2 (the coordinator's rulings of 12-26, ruling 2;
/// `contracts/scheduling/README.md`, "Fact Refresh"): `candidate`, held because the amounts of
/// `pools` (by id) are unknown, as the fact refresh takes it: asking for their readings, the key and
/// reason a trigger that reads the pool asks for, lending its catalog rank before the score stage
/// with its manual offset. Its trigger is true and its feedback stop false, so it is due as one whose
/// net benefit waits for a reading is. `None`, nothing asked, where the instance's resource books are
/// not in use, and where no reading of the instance supplies them.
fn asking_for_pools<'p>(
    context: &PlacementContext<'_>,
    candidate: &PlacementCandidate,
    task_work: &TaskWork,
    pools: impl IntoIterator<Item = &'p str>,
) -> Option<AffectedCandidate> {
    if !context
        .pool_values
        .given()
        .books()
        .used_on(&candidate.instance_id)
    {
        return None;
    }
    let suggestions = pools
        .into_iter()
        .filter_map(|pool_id| context.pool_specs.get(pool_id))
        .map(|pool| resource_suggestion(pool, context.facts, context.pool_values, context.time))
        .collect::<Vec<_>>();
    let instance = context
        .facts
        .instances
        .iter()
        .find(|instance| instance.instance_id == candidate.instance_id)?;
    asking_candidate(context, candidate, task_work, instance, &suggestions, false)
}

/// Workflow #522 BOOK-B4b-3 (the coordinator's rulings of 12-26 on B4b, question 3;
/// `contracts/scheduling/README.md`, "Fact Refresh", *A hold its row would lift*): `candidate`, held by a
/// spending gate though the rows of the keys of `pools` (by id) hold enough ([`LiftingReads::pools`]),
/// as the fact refresh takes it: asking for the readings of those keys, `fact_stale`. The pools are
/// known, so [`resource_suggestion`] would name none of them. `held_not_positive` as
/// [`AffectedCandidate::held_not_positive`] says. `None` without a pool.
fn asking_for_reads(
    context: &PlacementContext<'_>,
    candidate: &PlacementCandidate,
    task_work: &TaskWork,
    pools: &[String],
    held_not_positive: bool,
) -> Option<AffectedCandidate> {
    let suggestions = pools
        .iter()
        .filter_map(|pool_id| context.pool_specs.get(pool_id.as_str()))
        .filter_map(|pool| match &pool.observation {
            ObservationRef::Fact { fact_key } => Some(DetectionSuggestion {
                scope: pool.scope.clone(),
                fact_key: fact_key.clone(),
                reason: unknown_token(UnknownReason::FactStale).to_owned(),
            }),
            ObservationRef::ListRows { .. } | ObservationRef::Outcome { .. } => None,
        })
        .collect::<Vec<_>>();
    let instance = context
        .facts
        .instances
        .iter()
        .find(|instance| instance.instance_id == candidate.instance_id)?;
    asking_candidate(
        context,
        candidate,
        task_work,
        instance,
        &suggestions,
        held_not_positive,
    )
}

/// The judged or held `candidate` as the fact refresh takes it, asking for the readings
/// `suggestions` name ([`fact_refresh::predicate_keys`]), with the rank it lends the reader: its
/// catalog rank before the score stage, with its manual offset (D2 model §3.4); `None` when no
/// reading of the instance answers any of them. `held_not_positive` as
/// [`AffectedCandidate::held_not_positive`] says.
fn asking_candidate(
    context: &PlacementContext<'_>,
    candidate: &PlacementCandidate,
    task_work: &TaskWork,
    instance: &InstanceSnapshot,
    suggestions: &[DetectionSuggestion],
    held_not_positive: bool,
) -> Option<AffectedCandidate> {
    let keys = fact_refresh::predicate_keys(suggestions, instance, context.left_out);
    if keys.is_empty() {
        return None;
    }
    let mut rank = candidate.rank.clone();
    if let Some(record) = task_work.record.as_ref() {
        rank.total_score = record.base_total;
    }
    Some(AffectedCandidate {
        work_index: candidate.work_index,
        instance_id: candidate.instance_id.clone(),
        rank: offset_rank(
            &rank,
            context.facts,
            &candidate.task_id,
            &candidate.instance_id,
        ),
        keys,
        predicate: false,
        held_not_positive,
    })
}

/// Workflow #411 B16 part 2: the reserve views of every candidate whose task declares
/// `reserves`, by work index; a pool's amount is its projection at the evaluation, as the
/// `resource_projection` predicate reads it. Workflow #522 BOOK-B4a-2: of a pool whose key has a row
/// in force, as the task's reserve reads it ([`PoolValues::reserve`]); fix round 1: the selection
/// fields, which take no other task's consumption off, by the lower of the pool's two amounts
/// themselves.
fn reserve_views(
    catalog: &CompiledCatalog,
    context: &PlacementContext<'_>,
    candidates: &[PlacementCandidate],
) -> PolicyEvaluationResult<BTreeMap<usize, Vec<crate::resource_targets::ReserveView>>> {
    let mut views = BTreeMap::new();
    for candidate in candidates {
        let task = catalog_task(catalog, &candidate.task_id)?;
        // SCHED-C1f1: the candidate's consumption in effect on its instance.
        let amounts = context.amounts.on(&candidate.instance_id);
        let reserved = crate::resource_targets::reserve_views_with(task, amounts, |pool_id| {
            let spec = context.pool_specs.get(pool_id).ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "compiled catalog references missing pool '{pool_id}'"
                ))
            })?;
            let Some(reading) = context.pool_values.reserve(pool_id, &task.id) else {
                return Ok(None);
            };
            Ok(Some((
                project_pool_value(spec, reading.bound, &reading.snapshot, context.time.unix_ms)?,
                next_pool_projection_change(
                    spec,
                    reading.bound,
                    &reading.snapshot,
                    context.time.unix_ms,
                )?,
            )))
        })?;
        if let Some(mut reserved) = reserved {
            for view in &mut reserved {
                view.booked = context.pool_values.reserves_book(&view.pool_id, &task.id);
                view.lower_after = lower_after(context, view)?;
                view.row = row_amounts(context, &view.pool_id)?;
            }
            views.insert(candidate.work_index, reserved);
        }
    }
    Ok(views)
}

/// Workflow #522 BOOK-B4a-2 fix round 1: what a run would leave in the pool of `view` by the reading
/// its reserve did not take, where the pool's key has a row in force and that reading's own amount is
/// the lower (`crate::resource_targets::ReserveView::lower_after`); `None` otherwise.
fn lower_after(
    context: &PlacementContext<'_>,
    view: &crate::resource_targets::ReserveView,
) -> PolicyEvaluationResult<Option<i64>> {
    let (Some(spec), Some(other), Some(taken), Some(after)) = (
        context.pool_specs.get(view.pool_id.as_str()),
        context.pool_values.spending(&view.pool_id, !view.booked),
        view.projected,
        view.after,
    ) else {
        return Ok(None);
    };
    let other = project_pool_value(spec, other.bound, &other.snapshot, context.time.unix_ms)?;
    Ok(taken
        .checked_sub(other)
        .filter(|less| *less > 0)
        .and_then(|less| after.checked_sub(i64::try_from(less).ok()?)))
}

/// Workflow #522 BOOK-B4b-3: the amounts of the covering row of the pool `pool_id`'s key at the
/// evaluation, without and with a gain no reading showed ([`PoolValues::covering_row`]), as a reserve
/// reads an amount: projected, no task's consumption off.
fn row_amounts(
    context: &PlacementContext<'_>,
    pool_id: &str,
) -> PolicyEvaluationResult<Option<crate::resource_targets::RowAmounts>> {
    let (Some(spec), Some(row)) = (
        context.pool_specs.get(pool_id),
        context.pool_values.covering_row(pool_id),
    ) else {
        return Ok(None);
    };
    let projected = |reading: &PoolReading<'_>| {
        project_pool_value(spec, reading.bound, &reading.snapshot, context.time.unix_ms)
    };
    Ok(Some(crate::resource_targets::RowAmounts {
        without_gain: projected(row.without_gain)?,
        with_gain: projected(row.with_gain)?,
    }))
}

fn catalog_task<'a>(
    catalog: &'a CompiledCatalog,
    task_id: &str,
) -> PolicyEvaluationResult<&'a TaskSpec> {
    catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or_else(|| {
            PolicyEvaluationError::invalid(format!(
                "candidate task '{task_id}' is missing from the catalog"
            ))
        })
}

/// LF-1 (register §1.509): by work index, the pools whose lines take part in a candidate's spend
/// values, each with its [`crate::resource_targets::LineView`] ([`spend_lines`]).
type SpendLines<'a> = BTreeMap<usize, Vec<(&'a str, crate::resource_targets::LineView)>>;

/// #455 SL3 (register §1.559): by work index, the pools whose spending a line in effect governs
/// that a judged candidate consumes on net, each with its
/// [`crate::resource_targets::LineAllowance`] ([`line_allowances`]).
type LineAllowances<'a> = BTreeMap<usize, Vec<(&'a str, crate::resource_targets::LineAllowance)>>;

/// #455 SL3 (register §1.559; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs", "The turns"): by work index, for each judged candidate of `candidates` (the gate's,
/// past it), each pool it consumes that writes `spend_line`, has a line `L` in effect on its
/// instance and is consumed on net (`c ≥ 1`), read as the pressing reads it
/// ([`benefit::line_read`]), each once in its `consumes` order, with what the line lets its run
/// spend: `max(r − L, c)`. A candidate without such a pool, and every candidate the gate does not
/// judge, has no entry; a pool whose amount is not known gives none (such a candidate is no
/// candidate past the gate).
fn line_allowances<'a>(
    catalog: &'a CompiledCatalog,
    facts: &EvaluationFacts,
    context: &PlacementContext<'_>,
    candidates: &[PlacementCandidate],
) -> PolicyEvaluationResult<LineAllowances<'a>> {
    let mut allowances = LineAllowances::new();
    for candidate in candidates.iter().filter(|candidate| candidate.judged) {
        let task = catalog_task(catalog, &candidate.task_id)?;
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == candidate.instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "judged candidate's instance '{}' is missing from the snapshot",
                    candidate.instance_id
                ))
            })?;
        let mut views: Vec<(&str, crate::resource_targets::LineAllowance)> = Vec::new();
        for effect in &task.consumes {
            let pool_id = effect.pool_id.as_str();
            if views.iter().any(|(seen, _)| *seen == pool_id) {
                continue;
            }
            let Some(pool) = benefit::spend_line_pool(pool_id, instance, context) else {
                continue;
            };
            if let benefit::LineRead::Read {
                line,
                reading,
                spent,
                ..
            } = benefit::line_read(task, instance, context, facts, pool)?
            {
                let above = reading.saturating_sub(i128::from(line));
                views.push((
                    pool_id,
                    crate::resource_targets::LineAllowance {
                        allowance: u64::try_from(above.max(i128::from(spent))).unwrap_or(u64::MAX),
                        consumes: spent,
                    },
                ));
            }
        }
        if !views.is_empty() {
            allowances.insert(candidate.work_index, views);
        }
    }
    Ok(allowances)
}

/// #455 SL3: the [`crate::resource_targets::LineAllowance`] of `pool_id` among `views`.
fn line_allowance_of(
    views: Option<&[(&str, crate::resource_targets::LineAllowance)]>,
    pool_id: &str,
) -> Option<crate::resource_targets::LineAllowance> {
    views
        .and_then(|views| views.iter().find(|(id, _)| *id == pool_id))
        .map(|(_, view)| *view)
}

/// LF-1 (register §1.509; `contracts/scheduling/README.md`, "Task Reserves", "Capped spending
/// order"): by work index, the pools each judged candidate consumes whose lines take part in its
/// spend values ([`capped::line_view`]), each once, in its `consumes` order; a candidate of a
/// capped block reads its block's pool as the head of the episode, the candidate the order
/// dispatches with `capped_spend`. A candidate without such a pool, and every candidate the lines
/// do not constrain (one that is not judged: a manual request, a chain rider, an unmarked task),
/// has no entry.
fn spend_lines<'a>(
    catalog: &'a CompiledCatalog,
    facts: &EvaluationFacts,
    context: &PlacementContext<'_>,
    candidates: &[PlacementCandidate],
) -> PolicyEvaluationResult<SpendLines<'a>> {
    let mut lines = SpendLines::new();
    for candidate in candidates.iter().filter(|candidate| candidate.judged) {
        let task = catalog_task(catalog, &candidate.task_id)?;
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == candidate.instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "judged candidate's instance '{}' is missing from the snapshot",
                    candidate.instance_id
                ))
            })?;
        let mut views: Vec<(&str, crate::resource_targets::LineView)> = Vec::new();
        for effect in &task.consumes {
            let pool_id = effect.pool_id.as_str();
            if views.iter().any(|(seen, _)| *seen == pool_id) {
                continue;
            }
            let pool = context.pool_specs.get(pool_id).ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "compiled catalog references missing pool '{pool_id}'"
                ))
            })?;
            let head = candidate
                .capped
                .as_ref()
                .is_some_and(|slot| slot.pool_id == pool_id);
            if let Some(view) = capped::line_view(context, facts, instance, pool, task, head)? {
                views.push((pool_id, view));
            }
        }
        if !views.is_empty() {
            lines.insert(candidate.work_index, views);
        }
    }
    Ok(lines)
}

/// Workflow #522 BOOK-B4a-2 fix round 1: the pools, by id, whose key's row stopped while the record
/// it rests on is current: what a goal on one lacks is not known, where without a book the record
/// would say it. Empty where no row is given.
fn stopped_pools(context: &PlacementContext<'_>, facts: &EvaluationFacts) -> BTreeSet<String> {
    let given = context.pool_values.given();
    let now = context.time.unix_ms;
    context
        .pool_specs
        .values()
        .filter(|pool| {
            matches!(
                pool_book(pool, facts, given),
                Some(GivenBookState::Stopped { .. })
            ) && pool_record_times(pool, facts, given).is_some_and(|(observed, expiry)| {
                observed <= now && expiry.is_none_or(|expiry| now <= expiry)
            })
        })
        .map(|pool| pool.id.clone())
        .collect()
}

/// Workflow #522 BOOK-B4a-2 fix round 1 (the coordinator's ruling on the review's M1;
/// `contracts/scheduling/README.md`, "Task Reserves", *Turns a goal bounds*): the candidates of
/// `ranked` but those whose dispatch would be told its turns (`run_cap`, from the reserve views and
/// the lines `(reserves, lines)`) without the goal term it would have if the goal's pool were read:
/// `waiting` gives the pools a goal in force covers the candidate's task on whose key's row stopped,
/// and of them those whose gap bounds the turns
/// (`crate::resource_targets::gap_bounds_turns`) hold it. Without the term the turns would grow from
/// what the goal lacks to all the reserves and the lines pay for. A held one is deferred with
/// `pool_line_held` `goal_pool_book_stopped` naming the first such pool, takes no part in the
/// allocation, nor, fix round 2, in the rest of a capped round that offered it ([`capped::settle`]),
/// and asks through `asks` for the readings of all of them ([`asking_for_pools`]). One told no turns,
/// or none to run (its reserve holds it for that), is kept.
#[allow(clippy::too_many_arguments)]
fn hold_unbounded_turns(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    context: &PlacementContext<'_>,
    ranked: Vec<PlacementCandidate>,
    work: &mut [TaskWork],
    (reserves, lines): (
        &BTreeMap<usize, Vec<crate::resource_targets::ReserveView>>,
        &SpendLines<'_>,
    ),
    waiting: impl Fn(&PlacementCandidate, &TaskSpec) -> Vec<String>,
    mut asks: Option<&mut Vec<AffectedCandidate>>,
) -> PolicyEvaluationResult<Vec<PlacementCandidate>> {
    let pools = &catalog.catalog().pools.pools;
    let mut kept = Vec::with_capacity(ranked.len());
    for candidate in ranked {
        let task = catalog_task(catalog, &candidate.task_id)?;
        let mut bounding = waiting(&candidate, task);
        bounding.retain(|pool_id| crate::resource_targets::gap_bounds_turns(task, pools, pool_id));
        let Some(first) = bounding
            .first()
            .and_then(|pool_id| context.pool_specs.get(pool_id.as_str()))
        else {
            kept.push(candidate);
            continue;
        };
        let taking_part = lines.get(&candidate.work_index);
        let in_effect = line_allowances(catalog, facts, context, std::slice::from_ref(&candidate))?;
        // Only whether there is a cap to bound is read: no other task's consumption, no gap.
        let told = crate::resource_targets::spend_values_with_lines(
            task,
            reserves.get(&candidate.work_index).map(Vec::as_slice),
            |pool_id| {
                taking_part
                    .and_then(|views| views.iter().find(|(id, _)| *id == pool_id))
                    .map(|(_, view)| *view)
            },
            |pool_id| {
                let views = in_effect.get(&candidate.work_index).map(Vec::as_slice);
                line_allowance_of(views, pool_id)
            },
            |_| 0,
            pools,
            |_| None,
        );
        if told.run_cap.is_none_or(|turns| turns == 0) {
            kept.push(candidate);
            continue;
        }
        let unknown_reason = context
            .pool_values
            .unknown_reason(first, facts, context.time);
        let task_work = &mut work[candidate.work_index];
        task_work.state = SchedulingDecisionState::Deferred;
        task_work
            .reasons
            .push(capped::unknown_goal_reason(first, unknown_reason));
        if let Some(affected) = &mut asks {
            let unread = bounding.iter().map(String::as_str);
            affected.extend(asking_for_pools(context, &candidate, task_work, unread));
        }
    }
    Ok(kept)
}

/// Workflow #411 B16 part 2: the consumption the reserved pools' latest readings do not show yet
/// (`crate::resource_targets::unshown_consumption`), which the reserve gate's step 3 takes and,
/// SS-6, the allowances take too. Workflow #522 BOOK-B4a-2 fix round 1: by the readings of the
/// pools' records, and by the rows of those a reserve reads its row's amount of; BOOK-B4b-3: and of
/// those whose row covers the runs before it, which a held candidate's reserve is judged by again.
fn reserve_unshown<'a>(
    catalog: &'a CompiledCatalog,
    facts: &'a EvaluationFacts,
    context: &PlacementContext<'_>,
    reserves: &'a BTreeMap<usize, Vec<crate::resource_targets::ReserveView>>,
) -> PolicyEvaluationResult<crate::resource_targets::ReserveUnshown<'a>> {
    let by = |row: bool| {
        let pools = reserves
            .values()
            .flatten()
            .filter(|view| view.booked == row || (row && view.row.is_some()))
            .map(|view| view.pool_id.as_str())
            .collect::<BTreeSet<_>>();
        crate::resource_targets::unshown_consumption(
            &catalog.catalog().tasks.tasks,
            &facts.tasks,
            &pools,
            |pool_id| {
                context
                    .pool_values
                    .spending(pool_id, row)
                    .map(|reading| reading.snapshot.observed_at_unix_ms)
            },
            context.amounts,
        )
    };
    Ok(crate::resource_targets::ReserveUnshown {
        records: by(false)?,
        rows: by(true)?,
    })
}

/// Workflow #411 B16 part 2: the reserve gate over the ranked candidates
/// (`crate::resource_targets::hold_reserves`), in allocation order. A held candidate is deferred
/// with its `resource_reserve_insufficient` reason, and wakes at the next step of a regenerating
/// pool; it takes no part in the allocation. `unshown` is [`reserve_unshown`]'s.
///
/// #455 RR3e fix round 1 (register §1.560, ruling 4): a held candidate one of whose reserved pools
/// has no known amount because the runs left it unread, read from rows of a list, waits on that
/// list (`waits`, not due).
///
/// Workflow #522 BOOK-B4a-2 (ruling 2): where the resource books are in use, one held because a
/// reserved pool's amount is unknown asks for the readings of its reserved pools of unknown amount
/// through `asks`, when the fact refresh takes any. BOOK-B4b-3: so does one its reserves hold though
/// what its pools' covering rows hold would let it run, for the readings of those pools
/// ([`asking_for_reads`]).
#[allow(clippy::too_many_arguments)]
fn apply_reserves(
    catalog: &CompiledCatalog,
    context: &PlacementContext<'_>,
    mut ranked: Vec<PlacementCandidate>,
    work: &mut [TaskWork],
    reserves: &BTreeMap<usize, Vec<crate::resource_targets::ReserveView>>,
    unshown: &crate::resource_targets::ReserveUnshown<'_>,
    waits: &mut ListWaits,
    mut asks: Option<&mut Vec<AffectedCandidate>>,
) -> PolicyEvaluationResult<Vec<PlacementCandidate>> {
    // The allocation order (the round's own sort), without moving the candidates; SS-2h: a capped
    // block at its lead's place.
    capped::assign_leads(&mut ranked);
    let tiers = benefit_tiers(catalog);
    let mut order = (0..ranked.len()).collect::<Vec<_>>();
    order.sort_by(|left, right| {
        allocation_order(&ranked[*left], &ranked[*right], tiers, context.turns)
    });
    let candidates = order
        .iter()
        .enumerate()
        .map(|(position, &index)| -> PolicyEvaluationResult<_> {
            let candidate = &ranked[index];
            Ok(crate::resource_targets::ReserveCandidate {
                task: catalog_task(catalog, &candidate.task_id)?,
                instance_id: candidate.instance_id.as_str(),
                // SS-2b: with tiers, an instance's candidates are taken in the allocation order
                // (the tier, then the net benefit), not by their score.
                effective_milli: if tiers {
                    i64::try_from(position).map_or(i64::MIN, |position| -position)
                } else {
                    candidate.rank.effective_milli
                },
                views: reserves.get(&candidate.work_index).map(Vec::as_slice),
            })
        })
        .collect::<PolicyEvaluationResult<Vec<_>>>()?;
    let mut held = order
        .into_iter()
        .zip(crate::resource_targets::hold_reserves(
            &candidates,
            unshown,
            context.amounts,
        )?)
        .filter_map(|(index, hold)| hold.map(|hold| (index, hold)))
        .collect::<BTreeMap<_, _>>();
    let mut admitted = Vec::with_capacity(ranked.len());
    for (index, candidate) in ranked.into_iter().enumerate() {
        let Some(hold) = held.remove(&index) else {
            admitted.push(candidate);
            continue;
        };
        let task_work = &mut work[candidate.work_index];
        task_work.state = SchedulingDecisionState::Deferred;
        task_work.reasons.push(hold.reason);
        if let Some(wake) = hold
            .wake_unix_ms
            .filter(|wake| *wake > context.time.unix_ms)
        {
            task_work.next_wake_unix_ms = min_wake(task_work.next_wake_unix_ms, Some(wake));
        }
        for view in reserves
            .get(&candidate.work_index)
            .into_iter()
            .flatten()
            .filter(|view| view.after.is_none())
        {
            if let Some(list) = context
                .pool_specs
                .get(view.pool_id.as_str())
                .copied()
                .and_then(|pool| list_reading::unread_list(pool, context.pool_values))
            {
                waits.note(&candidate.instance_id, list, &candidate.task_id, false);
            }
        }
        if hold.amount_unknown
            && let Some(affected) = &mut asks
        {
            let unknown = reserves
                .get(&candidate.work_index)
                .into_iter()
                .flatten()
                .filter(|view| view.after.is_none())
                .map(|view| view.pool_id.as_str());
            affected.extend(asking_for_pools(context, &candidate, task_work, unknown));
        }
        if let Some(affected) = &mut asks {
            affected.extend(asking_for_reads(
                context,
                &candidate,
                task_work,
                &hold.reads.pools,
                false,
            ));
        }
    }
    Ok(admitted)
}

/// Runs the selection document once per instance over that instance's eligible candidates
/// and its own fact projection, under the collect option. Per-candidate scores do not depend
/// on the other candidates, so grouping by instance changes nothing but which facts the
/// snapshot can answer. The document's `on_unknown` clauses do not apply at this layer: a
/// candidate that meets an unknown input is deferred on its own, and the evaluation goes on.
fn score_candidates(
    policy: &SelectionPolicy,
    facts: &EvaluationFacts,
    time: EvaluationTime,
    candidates: &[PlacementCandidate],
    reserves: &BTreeMap<usize, Vec<crate::resource_targets::ReserveView>>,
    left_out: &LeftOutFacts,
    given: &GivenPoolReadings,
) -> PolicyEvaluationResult<Vec<Option<CandidateScore>>> {
    let mut by_instance: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        by_instance
            .entry(candidate.instance_id.as_str())
            .or_default()
            .push(index);
    }
    let mut scores = vec![None; candidates.len()];
    for (instance_id, indices) in by_instance {
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "candidate instance '{instance_id}' is missing from the snapshot"
                ))
            })?;
        let projection = instance_fact_projection(facts, given.books(), instance, time.unix_ms);
        let snapshot = SelectionFactSnapshot {
            snapshot_id: facts.fact_snapshot_id.clone(),
            snapshot_at_unix_ms: time.unix_ms,
            facts: projection.entries,
        };
        let selection_candidates = indices
            .iter()
            .map(|&index| {
                selection_candidate(
                    &candidates[index],
                    &projection.fields,
                    reserves
                        .get(&candidates[index].work_index)
                        .map(Vec::as_slice),
                )
            })
            .collect::<PolicyEvaluationResult<Vec<_>>>()?;
        let collected = actingcommand_selection_policy::evaluate_collect(
            policy,
            &selection_candidates,
            &snapshot,
            time.unix_ms,
        )
        .map_err(|error| {
            PolicyEvaluationError::selection_invalid(format!("instance '{instance_id}': {error}"))
        })?;
        for (&index, selection_candidate) in indices.iter().zip(&selection_candidates) {
            let result = collected
                .iter()
                .find(|result| result.candidate_id == selection_candidate.candidate_id)
                .ok_or_else(|| {
                    PolicyEvaluationError::selection_invalid(format!(
                        "verdict for candidate '{}' is missing",
                        selection_candidate.candidate_id
                    ))
                })?;
            // The facts a score read: a `fact` source carries its own bound, an instance-fact
            // field its record's expiry; a fixed field has none. A `keyed_fact` read never comes
            // back here (the collect option refuses a record-list document), so it is a fact
            // source only to keep the match total.
            let known_until_unix_ms = result
                .known_inputs
                .iter()
                .filter_map(|known| match &known.input {
                    ValueRef::Fact { .. } | ValueRef::KeyedFact { .. } => known.known_until_unix_ms,
                    // Workflow #357 DB-2: the collect option refuses a document that declares a
                    // table, so this arm only keeps the match total; so does Workflow #428
                    // S168-5a's, a list maximum reading a table.
                    ValueRef::Table { .. } | ValueRef::TableMaxOverList { .. } => None,
                    ValueRef::Field { field } => projection.field_expiries.get(field).copied(),
                })
                .min();
            scores[index] = Some(match &result.verdict {
                CollectedVerdict::Scored { score_milli } => CandidateScore::Scored {
                    score_milli: *score_milli,
                    known_until_unix_ms,
                },
                CollectedVerdict::GateRejected { gate_id } => CandidateScore::Unscored {
                    gate_id: gate_id.clone(),
                    known_until_unix_ms,
                },
                CollectedVerdict::Unknown { inputs } => {
                    unknown_inputs(instance_id, inputs, &projection.unknown_fields, left_out)
                }
            });
        }
    }
    Ok(scores)
}

/// The instance fact families recognition writes: the realistic keys (model §3.1). SS-5: the
/// keys a reading mark writes, so the only keys `on_unknown: probe` may name.
pub(crate) const REALISTIC_FACT_PREFIXES: [&str; 2] = ["resource.", "inventory."];

/// What a candidate the document met unknown inputs for carries, by the first row of model
/// §3.7 that matches:
///
/// 1. any input that is not a realistic key (an instruction key, pack data, a fixed field or a
///    lookup that covers no value) gives one `selection_input_unknown` per gate or term that
///    met one: a reading cannot supply it;
/// 2. otherwise every unknown key, once, with the rule that read it first, for the fact refresh
///    (D2-S4) or, without it, for `fact_refresh_unbound` with no reader problem (D2-S1,
///    decision D6).
///
/// #428 S168-LB1a: a key the Runtime's projection left out for the instance (`left_out`) is no
/// realistic input: a reading cannot shorten its list, so it takes row 1.
fn unknown_inputs(
    instance_id: &str,
    inputs: &[UnknownInput],
    unknown_fields: &BTreeMap<String, UnknownReason>,
    left_out: &LeftOutFacts,
) -> CandidateScore {
    let inputs = inputs
        .iter()
        .map(|unknown| {
            let (key, unknown_reason) = match &unknown.input {
                // The collect option refuses a record-list document, so a `keyed_fact` input is
                // never listed; its list's fact key keeps the match total.
                ValueRef::Fact { fact_key } | ValueRef::KeyedFact { fact_key, .. } => {
                    (fact_key.as_str(), unknown.reason)
                }
                // Workflow #357 DB-2: never listed either, for the same reason; its table id
                // names no real key and keeps the match total. Workflow #428 S168-5a: the same
                // for a list maximum.
                ValueRef::Table { table_id, .. } | ValueRef::TableMaxOverList { table_id, .. } => {
                    (table_id.as_str(), unknown.reason)
                }
                // A field that names an instance fact whose record has expired is read as
                // expired, not as missing (decision D1); Workflow #522 BOOK-B4a-2: one whose key's
                // row stopped, as stale.
                ValueRef::Field { field } => (
                    field.as_str(),
                    unknown_fields
                        .get(field)
                        .copied()
                        .filter(|_| unknown.reason == UnknownReason::FieldMissing)
                        .unwrap_or(unknown.reason),
                ),
            };
            (unknown.rule_id.as_str(), key, unknown_reason)
        })
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    if inputs.iter().all(|(_, key, unknown_reason)| {
        is_realistic_on(key, *unknown_reason, instance_id, left_out)
    }) {
        CandidateScore::RefreshNeeded(
            inputs
                .iter()
                .filter(|(_, key, _)| seen.insert(*key))
                .map(|(rule_id, key, unknown_reason)| RefreshKey {
                    fact_key: (*key).to_owned(),
                    unknown_reason: *unknown_reason,
                    rule_id: Some((*rule_id).to_owned()),
                })
                .collect(),
        )
    } else {
        let unread = inputs
            .iter()
            .filter(|(_, key, unknown_reason)| {
                !is_realistic_on(key, *unknown_reason, instance_id, left_out)
            })
            .collect::<Vec<_>>();
        CandidateScore::InputUnknown {
            reasons: unread
                .iter()
                .filter(|(rule_id, _, _)| seen.insert(*rule_id))
                .map(|(rule_id, _, unknown_reason)| {
                    reason_with(
                        Outcome::new(PolicyCode::SelectionInputUnknown)
                            .instance_id(instance_id)
                            .rule_id(*rule_id)
                            .unknown_reason(UnknownReasonToken(*unknown_reason)),
                        format!(
                            "instance_id={instance_id} rule_id={rule_id} unknown_reason={}",
                            unknown_token(*unknown_reason)
                        ),
                    )
                })
                .collect(),
            inputs: unread.iter().map(|(_, key, _)| (*key).to_owned()).collect(),
        }
    }
}

/// A realistic input: a key of a family recognition writes, read without a lookup miss (model
/// §3.1). A lookup that covers no value is not something a reading can fix.
fn is_realistic(key: &str, unknown_reason: UnknownReason) -> bool {
    unknown_reason != UnknownReason::LookupMiss
        && REALISTIC_FACT_PREFIXES
            .iter()
            .any(|prefix| key.starts_with(prefix))
}

/// #428 S168-LB1a: [`is_realistic`] on the instance `instance_id`, where a key the Runtime's
/// projection left out for it (`left_out`) is no realistic input either.
fn is_realistic_on(
    key: &str,
    unknown_reason: UnknownReason,
    instance_id: &str,
    left_out: &LeftOutFacts,
) -> bool {
    is_realistic(key, unknown_reason) && !left_out.covers(instance_id, key)
}

/// A selection-policy reason as a token of the catalog vocabulary `unknown_reason`, so a reason's
/// outcome can carry it (Workflow #378 A2-P).
#[derive(Clone, Copy)]
pub(crate) struct UnknownReasonToken(pub(crate) UnknownReason);

impl VocabularyToken for UnknownReasonToken {
    const VOCABULARY: &'static str = "unknown_reason";

    fn token(self) -> &'static str {
        unknown_token(self.0)
    }
}

/// The token of the `unknown_reason` vocabulary for one selection-policy reason.
pub(crate) const fn unknown_token(unknown_reason: UnknownReason) -> &'static str {
    match unknown_reason {
        UnknownReason::FactMissing => "fact_missing",
        UnknownReason::FactExpired => "fact_expired",
        UnknownReason::FactStale => "fact_stale",
        UnknownReason::FactLowConfidence => "fact_low_confidence",
        UnknownReason::FactNotScalar => "fact_not_scalar",
        UnknownReason::FieldMissing => "field_missing",
        // The vocabulary token shares the registered code's spelling.
        UnknownReason::TypeMismatch => SharedCode::TypeMismatch.as_str(),
        UnknownReason::LookupMiss => "lookup_miss",
    }
}

struct InstanceFactProjection {
    entries: BTreeMap<String, SelectionFactEntry>,
    fields: BTreeMap<String, ScalarValue>,
    /// The expiry of each field whose record has one.
    field_expiries: BTreeMap<String, u64>,
    /// The keys whose record holds a scalar and carry no field all the same, each with why: the
    /// record has expired, or (Workflow #522 BOOK-B4a-2) its key's row stopped.
    unknown_fields: BTreeMap<String, UnknownReason>,
}

/// Projects the facts one instance can see (its own, its server's and its game's scope, the
/// most specific scope winning per key) into the snapshot the document reads as `fact`
/// sources and the scalar fields every candidate on that instance carries. A field holds only
/// a record that has not expired at `now_unix_ms`, by the predicate the fact contract and the
/// `fact` source share (D2 S1, decision D2); the snapshot keeps an expired record, which the
/// selection-policy crate reads as expired. Workflow #522 BOOK-B4a-2: a key whose row (`books`) is in
/// force reads its booked value, in both forms, with its record's own time, expiry and confidence;
/// one whose row stopped is unknown in both (`fact_stale`) while its record has not expired.
fn instance_fact_projection(
    facts: &EvaluationFacts,
    books: &GivenBooks,
    instance: &InstanceSnapshot,
    now_unix_ms: u64,
) -> InstanceFactProjection {
    let mut chosen: BTreeMap<&str, (u8, &ObservedFact)> = BTreeMap::new();
    for fact in &facts.facts {
        if !scope_matches_instance(&fact.scope, instance) {
            continue;
        }
        let specificity = activity_scope_specificity(&fact.scope);
        match chosen.get(fact.fact_key.as_str()) {
            Some((previous, _)) if *previous >= specificity => {}
            _ => {
                chosen.insert(fact.fact_key.as_str(), (specificity, fact));
            }
        }
    }
    let mut projection = InstanceFactProjection {
        entries: BTreeMap::new(),
        fields: BTreeMap::new(),
        field_expiries: BTreeMap::new(),
        unknown_fields: BTreeMap::new(),
    };
    for (key, (_, fact)) in chosen {
        let expired = fact
            .expires_at_unix_ms
            .is_some_and(|expiry| now_unix_ms > expiry);
        if !expired && books.stopped(fact) {
            let reason = UnknownReason::FactStale;
            projection.unknown_fields.insert(key.to_owned(), reason);
            projection
                .entries
                .insert(key.to_owned(), SelectionFactEntry::Unusable { reason });
            continue;
        }
        let read = match books.booked(fact) {
            Some((value, _)) => Ok(ScalarValue::Integer(value)),
            None => selection_scalar(&fact.value),
        };
        let entry = match read {
            Ok(value) => {
                match fact.expires_at_unix_ms {
                    Some(expiry) if now_unix_ms > expiry => {
                        projection
                            .unknown_fields
                            .insert(key.to_owned(), UnknownReason::FactExpired);
                    }
                    expiry => {
                        if let Some(expiry) = expiry {
                            projection.field_expiries.insert(key.to_owned(), expiry);
                        }
                        projection.fields.insert(key.to_owned(), value.clone());
                    }
                }
                SelectionFactEntry::Published {
                    value,
                    published_at_unix_ms: fact.observed_at_unix_ms,
                    expires_at_unix_ms: fact.expires_at_unix_ms,
                    confidence_milli: fact.confidence_milli,
                }
            }
            Err(reason) => SelectionFactEntry::Unusable { reason },
        };
        projection.entries.insert(key.to_owned(), entry);
    }
    projection
}

fn selection_scalar(value: &FactValue) -> Result<ScalarValue, UnknownReason> {
    match value {
        FactValue::Boolean(value) => Ok(ScalarValue::Boolean(*value)),
        FactValue::Integer(value) => Ok(ScalarValue::Integer(*value)),
        FactValue::String(value) => Ok(ScalarValue::String(value.clone())),
        FactValue::TimestampMs(value) | FactValue::DurationMs(value) => i64::try_from(*value)
            .map(ScalarValue::Integer)
            .map_err(|_| UnknownReason::TypeMismatch),
        FactValue::RecordList(_) => Err(UnknownReason::FactNotScalar),
    }
}

/// Workflow #411 B16 part 2: a candidate whose task declares reserves also carries, per reserved
/// pool, `task.consumes.<pool>` and, while the pool's amount is known, `task.after.<pool>` and
/// `task.reserve_gap.<pool>`.
fn selection_candidate(
    candidate: &PlacementCandidate,
    instance_fields: &BTreeMap<String, ScalarValue>,
    reserves: Option<&[crate::resource_targets::ReserveView]>,
) -> PolicyEvaluationResult<Candidate> {
    let aging_ms = i64::try_from(candidate.rank.aging_ms).map_err(|_| {
        PolicyEvaluationError::overflow(format!(
            "task '{}' aging exceeds the scoring range",
            candidate.task_id
        ))
    })?;
    let mut fields = instance_fields.clone();
    for (name, value) in [
        (
            "task.priority",
            ScalarValue::Integer(i64::from(candidate.rank.priority)),
        ),
        (
            "task.strategic_weight_milli",
            ScalarValue::Integer(i64::from(candidate.rank.strategic_weight_milli)),
        ),
        (
            "task.urgency_milli",
            ScalarValue::Integer(i64::from(candidate.rank.urgency_milli)),
        ),
        ("task.aging_ms", ScalarValue::Integer(aging_ms)),
        (
            "task.load_cost_milli",
            ScalarValue::Integer(i64::from(candidate.rank.load_cost_milli)),
        ),
        (
            "instance.affinity",
            ScalarValue::Boolean(candidate.affinity),
        ),
    ] {
        fields.insert(name.to_owned(), value);
    }
    for view in reserves.into_iter().flatten() {
        for (name, value) in view.fields()? {
            fields.insert(name, ScalarValue::Integer(value));
        }
    }
    Ok(Candidate {
        candidate_id: format!("{}@{}", candidate.task_id, candidate.instance_id),
        fields,
    })
}

/// Workflow #384 D2-S4 (D2 model §3.3, catalog predicates): a task whose undecided trigger or
/// feedback stop read unknown realistic keys in exactly its instance's scope is affected by
/// them, with the rank of its task on the instance (its catalog rank there, with its instance
/// override's priority, weight and load).
///
/// Workflow #411 6438574534 follow-up 2 (W2-A; contracts/scheduling/README.md, "Fact Refresh"):
/// R_I's own gates decide whether the reading can be placed, not the task's placement. An
/// unavailable instance, a missing activity profile and a host that cannot take R_I's light load
/// are R_I's gates, which give the task `fact_refresh_pending` or `fact_refresh_exhausted` with
/// the gate's code; the task's own load (a heavy-scene slot it would take, a load its host cannot
/// take) binds only its own dispatch, never the reading. A task its instance cannot run whatever
/// is read (its operation missing there, its instance override disabling it) raises no demand.
fn predicate_refresh(
    work_index: usize,
    task: &TaskSpec,
    state: Option<&TaskRuntimeSnapshot>,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'_>,
    facts: &EvaluationFacts,
    suggestions: &[DetectionSuggestion],
) -> PolicyEvaluationResult<Option<AffectedCandidate>> {
    let keys = fact_refresh::predicate_keys(suggestions, instance, context.left_out);
    if keys.is_empty() {
        return Ok(None);
    }
    let task_override = instance_override(task, instance);
    if pair_blocked(task, task_override, instance).is_some() {
        return Ok(None);
    }
    let (_, load, host) = placed_load(task, task_override, instance, context)?;
    let chain_head = context.chain_head(task, instance).map(|walk| walk.head);
    let rank = placed_rank(
        task,
        task_override,
        state,
        instance,
        context,
        load,
        host,
        chain_head,
    )?;
    Ok(Some(AffectedCandidate {
        work_index,
        instance_id: instance.instance_id.clone(),
        keys,
        rank: offset_rank(&rank, facts, &task.id, &instance.instance_id),
        predicate: true,
        held_not_positive: false,
    }))
}

/// The rank a candidate lends its instance's recognition maintenance package (D2 model §3.4):
/// its catalog rank with its manual offset, in the unit the score stage adds it in.
fn offset_rank(
    rank: &TaskRank,
    facts: &EvaluationFacts,
    task_id: &str,
    instance_id: &str,
) -> TaskRank {
    let offset = effective_priority_offset(facts, task_id, instance_id).unwrap_or(0);
    let mut rank = rank.clone();
    rank.total_score = rank
        .total_score
        .saturating_add(i64::from(offset).saturating_mul(1_000));
    rank
}

/// The instance-level entry wins over the task-level entry; neither means no offset.
fn effective_priority_offset(
    facts: &EvaluationFacts,
    task_id: &str,
    instance_id: &str,
) -> Option<i32> {
    let mut task_level = None;
    for offset in &facts.priority_offsets {
        if offset.task_id != task_id {
            continue;
        }
        match offset.instance_id.as_deref() {
            Some(instance) if instance == instance_id => return Some(offset.offset_milli),
            Some(_) => {}
            None => task_level = Some(offset.offset_milli),
        }
    }
    task_level
}

fn select_activity_profile<'a>(
    profiles: &'a [ActivityProfile],
    instance: &InstanceSnapshot,
) -> Option<&'a ActivityProfile> {
    profiles
        .iter()
        .filter(|profile| scope_matches_instance(&profile.scope, instance))
        .max_by(|left, right| {
            activity_scope_specificity(&left.scope)
                .cmp(&activity_scope_specificity(&right.scope))
                .then_with(|| right.id.cmp(&left.id))
        })
}

/// RR-1 (register §1.221): what a dispatch intent of a task on an instance carries besides its
/// pair that an immediate rerun's round is bound to: the activity profile it is admitted under and
/// its expected duration (`contracts/policy-suspension.md`, "Immediate rerun (R22)").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchTerms<'a> {
    pub activity_profile_id: &'a str,
    pub expected_duration_ms: u64,
}

/// Workflow #464 P1 fix round 2 (`contracts/standard-pack-authoring.md`, "A pending value"):
/// whether `task`'s trigger is a manual request (`benefit::manual_request`: an instruction of the
/// `session.` family required from the trigger's root through `all` alone), which the placement
/// never judges by its value. The one rule the placement reads, so that `standard-pack adopt`
/// answers by it.
pub fn is_manual_request(task: &TaskSpec) -> bool {
    manual_request(task)
}

/// RR-1 (register §1.221): the terms of the dispatch intent the evaluation builds for `task` on
/// `instance` with the pair's snapshot `state`: the activity profile the instance selects, and the
/// pair's expected duration E (SCH-M ED-1, at most the task's runtime ceiling), else the task's
/// declared duration. `None` when no profile matches the instance (the candidate is blocked with
/// `activity_profile_missing`). The candidate builder and the Runtime's immediate-rerun predicate
/// both read the terms here, so an evaluation offers an immediate rerun only on the terms its
/// intent will carry.
pub fn dispatch_terms<'a>(
    profiles: &'a [ActivityProfile],
    task: &TaskSpec,
    instance: &InstanceSnapshot,
    state: Option<&TaskRuntimeSnapshot>,
) -> Option<DispatchTerms<'a>> {
    let profile = select_activity_profile(profiles, instance)?;
    Some(DispatchTerms {
        activity_profile_id: profile.id.as_str(),
        expected_duration_ms: snapshot_expected_runtime(task, state)
            .unwrap_or(task.expected_duration_ms),
    })
}

/// RR-1 (register §1.221): [`dispatch_terms`] of `task_id` on `instance_id` as an evaluation of
/// `facts` under `catalog` reads them: the catalog's task, the facts' instance (one the task's
/// scope matches) and the pair's snapshot (the last one the facts list, as the evaluation keys
/// them). `None` when the evaluation builds no candidate of the pair for want of one of them.
pub fn evaluated_dispatch_terms<'a>(
    catalog: &'a CompiledCatalog,
    facts: &EvaluationFacts,
    task_id: &str,
    instance_id: &str,
) -> Option<DispatchTerms<'a>> {
    let bundle = catalog.catalog();
    let task = bundle.tasks.tasks.iter().find(|task| task.id == task_id)?;
    let instance = facts.instances.iter().find(|instance| {
        instance.instance_id == instance_id && scope_matches_instance(&task.scope, instance)
    })?;
    let state = facts
        .tasks
        .iter()
        .rev()
        .find(|state| state.task_id == task_id && state.instance_id == instance_id);
    dispatch_terms(&bundle.activity.profiles, task, instance, state)
}

/// One half-open occurrence of a declared activity window, in declaration order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityWindowOccurrence {
    pub local_day: i64,
    pub window_id: String,
    pub from_unix_ms: u64,
    pub until_unix_ms: u64,
}

impl ActivityWindowOccurrence {
    fn contains(&self, timestamp: u64) -> bool {
        self.from_unix_ms <= timestamp && timestamp < self.until_unix_ms
    }
}

/// Pure activity-window calculation shared with Runtime's admission owner.
pub fn activity_window_at(
    profile: &ActivityProfile,
    now_unix_ms: u64,
) -> PolicyEvaluationResult<Option<ActivityWindowOccurrence>> {
    const DAY_MS: i128 = 86_400_000;
    const MINUTE_MS: i128 = 60_000;
    for (index, window) in profile.windows.iter().enumerate() {
        let offset = i128::from(window.utc_offset_minutes) * MINUTE_MS;
        let local_ms = i128::from(now_unix_ms) + offset;
        let day = local_ms.div_euclid(DAY_MS);
        let minute = local_ms.rem_euclid(DAY_MS) / MINUTE_MS;
        let start = i128::from(window.start_minute_of_day);
        let end = i128::from(window.end_minute_of_day);
        let full_day = start == end;
        let active_day = if !full_day && start > end && minute < end {
            day - 1
        } else {
            day
        };
        let weekday = ((active_day + 3).rem_euclid(7) + 1) as u8;
        let active = full_day
            || if start < end {
                minute >= start && minute < end
            } else {
                minute >= start || minute < end
            };
        if !active || !window.weekdays.contains(&weekday) {
            continue;
        }
        let from = active_day * DAY_MS + if full_day { 0 } else { start * MINUTE_MS } - offset;
        let until = active_day * DAY_MS
            + if full_day {
                DAY_MS
            } else if start > end {
                DAY_MS + end * MINUTE_MS
            } else {
                end * MINUTE_MS
            }
            - offset;
        let local_day = i64::try_from(active_day)
            .map_err(|_| PolicyEvaluationError::overflow("activity window day overflowed"))?;
        return Ok(Some(ActivityWindowOccurrence {
            local_day,
            window_id: format!("{}:{local_day}:{index}", profile.id),
            from_unix_ms: u64::try_from(from.max(0))
                .map_err(|_| PolicyEvaluationError::overflow("activity window start overflowed"))?,
            until_unix_ms: u64::try_from(until)
                .map_err(|_| PolicyEvaluationError::overflow("activity window end overflowed"))?,
        }));
    }
    Ok(None)
}

/// The activity window open on `instance` at `time`: the window of the profile the instance
/// selects, as the window result before `feedback_stop` reads it. `None` when no profile matches
/// the instance or none of its windows is open.
fn current_activity_window(
    profiles: &[ActivityProfile],
    instance: &InstanceSnapshot,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Option<ActivityWindowOccurrence>> {
    Ok(select_activity_profile(profiles, instance)
        .map(|profile| activity_window_at(profile, time.unix_ms))
        .transpose()?
        .flatten())
}

/// The pair's snapshot `state` (the facts as the resets leave them) when its latest run settled in
/// `window`: a terminal state, and a completion that names the window and lies inside it. The one
/// reading of a settled run's window, which the window result before `feedback_stop` and a
/// `once_per_window` predicate both make.
fn settled_in_window<'a>(
    state: Option<&'a TaskRuntimeSnapshot>,
    window: &ActivityWindowOccurrence,
) -> Option<&'a TaskRuntimeSnapshot> {
    state.filter(|state| {
        state.terminal_state.is_some()
            && state.completed_window.as_ref().is_some_and(|result| {
                result.window_id == window.window_id && window.contains(result.completed_at_unix_ms)
            })
    })
}

/// The coordinator's ruling of 12-20 (`contracts/scheduling/README.md`, "Once per activity
/// window"): what a `once_per_window` predicate reads of the pair it is evaluated for: the
/// instance's current activity window ([`current_activity_window`]) and the pair's snapshot as the
/// resets leave it, which the window result before `feedback_stop` reads. Without a window (none
/// was read, no profile matches, none is open) and without a snapshot, the pair did not end
/// successfully in the window.
#[derive(Debug, Clone, Copy, Default)]
struct OwnWindow<'a> {
    window: Option<&'a ActivityWindowOccurrence>,
    state: Option<&'a TaskRuntimeSnapshot>,
}

impl OwnWindow<'_> {
    /// The window in which the pair's latest run settled as a success, whatever its outcome key:
    /// the current one, when it did ([`settled_in_window`]).
    fn succeeded_in(&self) -> Option<&ActivityWindowOccurrence> {
        let window = self.window?;
        settled_in_window(self.state, window)
            .filter(|state| state.terminal_state == Some(TaskTerminalState::Succeeded))
            .map(|_| window)
    }
}

/// Whether `task`'s trigger or `feedback_stop` writes a `once_per_window` predicate, at any depth.
fn names_once_per_window(task: &TaskSpec) -> bool {
    predicate_names_once_per_window(&task.trigger)
        || predicate_names_once_per_window(&task.feedback_stop)
}

fn predicate_names_once_per_window(predicate: &PredicateSpec) -> bool {
    match predicate {
        PredicateSpec::All { predicates } | PredicateSpec::Any { predicates } => {
            predicates.iter().any(predicate_names_once_per_window)
        }
        PredicateSpec::Not { predicate } => predicate_names_once_per_window(predicate),
        PredicateSpec::OncePerWindow {} => true,
        PredicateSpec::Clock { .. }
        | PredicateSpec::TimelineActive { .. }
        | PredicateSpec::ResourceProjection { .. }
        | PredicateSpec::Fact { .. }
        | PredicateSpec::RecordDeadline { .. }
        | PredicateSpec::FactTimeReached { .. }
        | PredicateSpec::DependencyCompleted { .. }
        | PredicateSpec::Outcome { .. } => false,
    }
}

/// The coordinator's ruling of 12-20 (`contracts/scheduling/README.md`, "No-progress guard"):
/// whether `predicate` holds by a `once_per_window` alone, whatever the other predicates read: a
/// `once_per_window`, an `all` each of whose members does, an `any` one of whose members does.
/// Nothing under a `not` does (a `once_per_window` there is refused).
fn holds_by_once_per_window(predicate: &PredicateSpec) -> bool {
    match predicate {
        PredicateSpec::OncePerWindow {} => true,
        PredicateSpec::All { predicates } => {
            !predicates.is_empty() && predicates.iter().all(holds_by_once_per_window)
        }
        PredicateSpec::Any { predicates } => predicates.iter().any(holds_by_once_per_window),
        PredicateSpec::Not { .. }
        | PredicateSpec::Clock { .. }
        | PredicateSpec::TimelineActive { .. }
        | PredicateSpec::ResourceProjection { .. }
        | PredicateSpec::Fact { .. }
        | PredicateSpec::RecordDeadline { .. }
        | PredicateSpec::FactTimeReached { .. }
        | PredicateSpec::DependencyCompleted { .. }
        | PredicateSpec::Outcome { .. } => false,
    }
}

pub(crate) const fn activity_scope_specificity(scope: &ScopeSelector) -> u8 {
    match scope {
        ScopeSelector::Instance { .. } => 3,
        ScopeSelector::Server { .. } => 2,
        ScopeSelector::Game { .. } => 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn rank_task(
    task: &TaskSpec,
    task_state: Option<&TaskRuntimeSnapshot>,
    instance: &InstanceSnapshot,
    profiles: &[ActivityProfile],
    pool_specs: &BTreeMap<&str, &PoolSpec>,
    pool_values: &PoolValues<'_>,
    priority: i16,
    task_weight: u16,
    load: ResourceLoad,
    host: &HostView,
    time: EvaluationTime,
) -> PolicyEvaluationResult<TaskRank> {
    let aging_ms = task_state
        .and_then(|state| state.eligible_since_unix_ms)
        .map(|since| time.unix_ms.saturating_sub(since))
        .unwrap_or(0);
    let matching_profiles: Vec<&ActivityProfile> = profiles
        .iter()
        .filter(|profile| scope_matches_instance(&profile.scope, instance))
        .collect();
    let profile_weight = matching_profiles
        .iter()
        .map(|profile| u32::from(profile.importance_milli))
        .max()
        .unwrap_or(0);
    let goal_weight = matching_profiles
        .iter()
        .flat_map(|profile| profile.goals.iter())
        .map(|goal| u32::from(goal.strategic_weight_milli))
        .max()
        .unwrap_or(0);
    let strategic_weight_milli = u32::from(task_weight)
        .saturating_add(profile_weight)
        .saturating_add(goal_weight);
    let deadline_urgency = matching_profiles
        .iter()
        .flat_map(|profile| profile.goals.iter())
        .map(|goal| deadline_urgency_milli(time.unix_ms, goal.deadline_unix_ms))
        .max()
        .unwrap_or(0);
    let resource_urgency = task
        .consumes
        .iter()
        .filter_map(|effect| resource_urgency_milli(effect, pool_specs, pool_values))
        .max()
        .unwrap_or(0);
    let urgency_milli = deadline_urgency.max(resource_urgency);

    let priority_score = i64::from(priority).saturating_mul(1_000_000);
    let aging_score = i64::try_from(aging_ms).unwrap_or(i64::MAX);
    let strategic_score = i64::from(strategic_weight_milli).saturating_mul(1_000);
    let urgency_score = i64::from(urgency_milli).saturating_mul(1_000);
    let contention_basis_points = host
        .third_party_pressure_basis_points
        .max(10_000u16.saturating_sub(host.host_responsiveness_basis_points));
    let contention_penalty = i64::from(load.cost_milli)
        .saturating_mul(i64::from(contention_basis_points))
        .saturating_mul(100);
    let total_score = priority_score
        .saturating_add(aging_score)
        .saturating_add(strategic_score)
        .saturating_add(urgency_score)
        .saturating_sub(contention_penalty);

    Ok(TaskRank {
        priority,
        aging_ms,
        strategic_weight_milli,
        urgency_milli,
        load_cost_milli: load.cost_milli,
        contention_penalty,
        total_score,
        effective_milli: 0,
    })
}

fn deadline_urgency_milli(now: u64, deadline: u64) -> u16 {
    const HORIZON_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
    if now >= deadline {
        return 1_000;
    }
    let remaining = deadline - now;
    if remaining >= HORIZON_MS {
        return 0;
    }
    u16::try_from((HORIZON_MS - remaining) * 1_000 / HORIZON_MS).unwrap_or(1_000)
}

fn resource_urgency_milli(
    effect: &ResourceEffectSpec,
    specs: &BTreeMap<&str, &PoolSpec>,
    values: &PoolValues<'_>,
) -> Option<u16> {
    let spec = specs.get(effect.pool_id.as_str())?;
    if matches!(spec.projection, PoolProjection::NonRegenerating { .. }) {
        return Some(0);
    }
    let reading = values.read(effect.pool_id.as_str())?;
    // A capacity is positive: a constant is validated so, a read one is required to be.
    let capacity = reading.bound.capacity();
    let ratio = reading.snapshot.value.min(capacity).saturating_mul(1_000) / capacity;
    u16::try_from(ratio).ok()
}

#[derive(Debug, Clone, Copy)]
struct ResourceLoad {
    cpu: u16,
    gpu: u16,
    io: u16,
    cost_milli: u16,
    heavy: bool,
}

impl ResourceLoad {
    /// A weighted load is heavy when `cpu_milli + gpu_milli + io_milli` reaches
    /// `heavy_threshold_milli`, the threshold of the host it would run on (Workflow #385 PM-CFG).
    fn new(value: &LoadProfile, heavy_threshold_milli: u64) -> Self {
        match value {
            LoadProfile::Light => Self {
                cpu: 100,
                gpu: 100,
                io: 100,
                cost_milli: 100,
                heavy: false,
            },
            LoadProfile::Heavy => Self {
                cpu: 700,
                gpu: 700,
                io: 700,
                cost_milli: 700,
                heavy: true,
            },
            LoadProfile::Weighted {
                cpu_milli,
                gpu_milli,
                io_milli,
            } => Self {
                cpu: *cpu_milli,
                gpu: *gpu_milli,
                io: *io_milli,
                cost_milli: (*cpu_milli).max(*gpu_milli).max(*io_milli),
                heavy: u64::from(*cpu_milli)
                    .saturating_add(u64::from(*gpu_milli))
                    .saturating_add(u64::from(*io_milli))
                    >= heavy_threshold_milli,
            },
        }
    }
}

/// One host as the round starts (Workflow #427-B): its capacity, which a task's own load is
/// placed against, and its heavy-scene slots. The round deducts nothing from it.
#[derive(Debug, Clone, Copy)]
struct HostView {
    cpu: u16,
    gpu: u16,
    io: u16,
    host_responsiveness_basis_points: u16,
    third_party_pressure_basis_points: u16,
    heavy_dispatch_limit: u16,
    /// The heavy policy dispatches admitted or running: the snapshot's
    /// `active_heavy_dispatches`, or the heavy ones of the run slots' admitted dispatches by this
    /// host's threshold when they are more. The snapshot's count is capped at the limit
    /// (`apply_to_resources`), so under pressure only the run slots give the real number; when
    /// the two disagree the larger counts, so no dispatch frees a slot before it settles.
    admitted_heavy_dispatches: u16,
    heavy_threshold_milli: u64,
}

impl HostView {
    fn new(value: &HostResourceSnapshot, run_slots: &RunSlots) -> Self {
        let admitted_heavy = run_slots
            .admitted_load_profiles
            .iter()
            .filter(|profile| ResourceLoad::new(profile, value.heavy_threshold_milli).heavy)
            .count();
        Self {
            cpu: value.cpu_available_milli,
            gpu: value.gpu_available_milli,
            io: value.io_available_milli,
            host_responsiveness_basis_points: value.host_responsiveness_basis_points,
            third_party_pressure_basis_points: value.third_party_pressure_basis_points,
            heavy_dispatch_limit: value.heavy_dispatch_limit,
            // `validate_run_slots` bounds the admitted dispatches to u16.
            admitted_heavy_dispatches: value
                .active_heavy_dispatches
                .max(u16::try_from(admitted_heavy).unwrap_or(u16::MAX)),
            heavy_threshold_milli: value.heavy_threshold_milli,
        }
    }

    /// Whether the task's own load fits the host's capacity (Workflow #427-B: the placement
    /// check; nothing is deducted for other dispatches).
    fn fits_capacity(&self, load: ResourceLoad) -> bool {
        self.cpu >= load.cpu && self.gpu >= load.gpu && self.io >= load.io
    }
}

/// Workflow #427-B: what the round has chosen so far against the shared run limits. A candidate
/// counts once it is selected; one an admission gate or a remedy defers takes no slot.
#[derive(Debug, Default)]
struct RoundSlots {
    /// The dispatches chosen in the round, on every instance.
    runs: u16,
    /// The heavy dispatches chosen in the round, per host.
    heavy: BTreeMap<String, u16>,
}

impl RoundSlots {
    /// The code and the reason that defer a candidate the shared run limits leave no slot for:
    /// `performance.pacing.max_concurrent_runs` first, which holds every candidate, then a heavy
    /// candidate's heavy-scene slots on its host.
    fn deferral(
        &self,
        run_slots: &RunSlots,
        host_id: &str,
        host: &HostView,
        load: ResourceLoad,
    ) -> Option<(PolicyCode, DecisionReason)> {
        if let Some(limit) = run_slots.max_concurrent_runs {
            // `validate_run_slots` bounds the admitted dispatches to u16.
            let admitted =
                u16::try_from(run_slots.admitted_load_profiles.len()).unwrap_or(u16::MAX);
            if u32::from(admitted) + u32::from(self.runs) >= u32::from(limit) {
                let code = PolicyCode::PolicyConcurrentRunsDeferred;
                return Some((
                    code,
                    slot_reason(code, admitted, self.runs, limit, "concurrent policy runs"),
                ));
            }
        }
        let chosen = self.heavy.get(host_id).copied().unwrap_or(0);
        if load.heavy
            && u32::from(host.admitted_heavy_dispatches) + u32::from(chosen)
                >= u32::from(host.heavy_dispatch_limit)
        {
            let code = PolicyCode::HeavySceneBudgetDeferred;
            return Some((
                code,
                slot_reason(
                    code,
                    host.admitted_heavy_dispatches,
                    chosen,
                    host.heavy_dispatch_limit,
                    &format!("host '{host_id}' heavy-scene slots"),
                ),
            ));
        }
        None
    }

    /// Counts a selected candidate against the shared run limits.
    fn choose(&mut self, host_id: &str, load: ResourceLoad) {
        self.runs = self.runs.saturating_add(1);
        if load.heavy {
            let chosen = self.heavy.entry(host_id.to_owned()).or_default();
            *chosen = chosen.saturating_add(1);
        }
    }
}

/// Workflow #427-B: the reason of a shared run limit with its numbers: `used` slots of
/// `limit_count`, `admitted_count` taken by dispatches admitted or running and
/// `round_selected_count` by dispatches chosen earlier in the round.
fn slot_reason(
    code: PolicyCode,
    admitted: u16,
    chosen: u16,
    limit: u16,
    slots: &str,
) -> DecisionReason {
    let used = u32::from(admitted) + u32::from(chosen);
    reason_with(
        Outcome::new(code)
            .used(used)
            .limit_count(limit)
            .admitted_count(admitted)
            .round_selected_count(chosen),
        format!(
            "{slots}: {used} of {limit} taken, {admitted} by dispatches admitted or running and \
             {chosen} chosen earlier in the round"
        ),
    )
}

/// Workflow #427-B: `max_concurrent_runs` is at least 1, and the admitted dispatches fit the
/// counts the reasons carry.
fn validate_run_slots(run_slots: &RunSlots) -> PolicyEvaluationResult<()> {
    if run_slots.max_concurrent_runs == Some(0)
        || u16::try_from(run_slots.admitted_load_profiles.len()).is_err()
    {
        return Err(PolicyEvaluationError::invalid(
            "the run slots' limit and admitted dispatches are invalid",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PredicateTruth {
    True,
    False,
    Unknown,
}

#[derive(Debug)]
struct PredicateEvaluation {
    truth: PredicateTruth,
    suggestions: Vec<DetectionSuggestion>,
    next_wake_unix_ms: Option<u64>,
    /// #503 WAKE fix round 1 (register §1.549; `contracts/scheduling/README.md`, "Below a pool's
    /// trigger line"): the earliest of the times `next_wake_unix_ms` is the least of that ends
    /// something, known by where it comes from: a time the predicate names for itself (a timeline
    /// interval's boundary, a clock's next occurrence or its grace's end, a fact's freshness end, a
    /// record's deadline), never the next projection step a `resource_projection` names, which is
    /// only when the evaluation reads the pool again. Only the asleep release reads it.
    end_unix_ms: Option<u64>,
    fresh_until_unix_ms: Option<u64>,
    /// Workflow #522 BOOK-B4a-2: the keys its evaluation read at their booked values.
    book_keys: BTreeSet<String>,
}

impl PredicateEvaluation {
    fn known(truth: bool, next_wake_unix_ms: Option<u64>) -> Self {
        Self {
            truth: if truth {
                PredicateTruth::True
            } else {
                PredicateTruth::False
            },
            suggestions: Vec::new(),
            next_wake_unix_ms,
            end_unix_ms: next_wake_unix_ms,
            fresh_until_unix_ms: None,
            book_keys: BTreeSet::new(),
        }
    }

    fn unknown(suggestion: DetectionSuggestion) -> Self {
        Self {
            truth: PredicateTruth::Unknown,
            suggestions: vec![suggestion],
            next_wake_unix_ms: None,
            end_unix_ms: None,
            fresh_until_unix_ms: None,
            book_keys: BTreeSet::new(),
        }
    }

    /// Wakes at `wake` too, a time that ends something (#503 WAKE fix round 1: no pool's step).
    fn wake_at(&mut self, wake: Option<u64>) {
        self.next_wake_unix_ms = min_wake(self.next_wake_unix_ms, wake);
        self.end_unix_ms = min_wake(self.end_unix_ms, wake);
    }
}

/// Evaluates `predicate` for the task whose own state on the decision's instance is
/// `task_state`. Workflow #411 P19: `task_state` is the task's own last result as the input holds
/// it, which no timeline reset clears: a `clock` reads its latest dispatch, `once_per_reading`'s
/// served check and `since_own_run`'s own run read it, and so does a `dependency_completed` that
/// names the task itself. Every other task is read from `facts`, as the resets leave it. The
/// coordinator's ruling of 12-20: a `once_per_window` reads `own`, the pair's current activity
/// window and its snapshot as the resets leave it.
#[allow(clippy::too_many_arguments)]
fn evaluate_predicate(
    predicate: &PredicateSpec,
    task_state: Option<&TaskRuntimeSnapshot>,
    own: OwnWindow<'_>,
    decision_scope: &ScopeSelector,
    facts: &EvaluationFacts,
    pool_specs: &BTreeMap<&str, &PoolSpec>,
    pool_values: &PoolValues<'_>,
    time: EvaluationTime,
    timeline_events: &BTreeMap<&str, &TimelineEvent>,
    reasons: &mut Vec<DecisionReason>,
) -> PolicyEvaluationResult<PredicateEvaluation> {
    match predicate {
        PredicateSpec::All { predicates } => {
            let mut suggestions = Vec::new();
            let mut next_wake = None;
            let mut end = None;
            let mut fresh_until = None;
            let mut unknown = false;
            let mut book_keys = BTreeSet::new();
            for child in predicates {
                let result = evaluate_predicate(
                    child,
                    task_state,
                    own,
                    decision_scope,
                    facts,
                    pool_specs,
                    pool_values,
                    time,
                    timeline_events,
                    reasons,
                )?;
                next_wake = min_wake(next_wake, result.next_wake_unix_ms);
                end = min_wake(end, result.end_unix_ms);
                fresh_until = min_wake(fresh_until, result.fresh_until_unix_ms);
                book_keys.extend(result.book_keys);
                match result.truth {
                    PredicateTruth::False => {
                        let mut falsified = PredicateEvaluation::known(false, next_wake);
                        falsified.end_unix_ms = end;
                        falsified.book_keys = book_keys;
                        return Ok(falsified);
                    }
                    PredicateTruth::Unknown => {
                        unknown = true;
                        suggestions.extend(result.suggestions);
                    }
                    PredicateTruth::True => {}
                }
            }
            Ok(PredicateEvaluation {
                truth: if unknown {
                    PredicateTruth::Unknown
                } else {
                    PredicateTruth::True
                },
                suggestions,
                next_wake_unix_ms: next_wake,
                end_unix_ms: end,
                fresh_until_unix_ms: fresh_until,
                book_keys,
            })
        }
        PredicateSpec::Any { predicates } => {
            let mut suggestions = Vec::new();
            let mut next_wake = None;
            let mut end = None;
            let mut unknown = false;
            let mut book_keys = BTreeSet::new();
            for child in predicates {
                let result = evaluate_predicate(
                    child,
                    task_state,
                    own,
                    decision_scope,
                    facts,
                    pool_specs,
                    pool_values,
                    time,
                    timeline_events,
                    reasons,
                )?;
                next_wake = min_wake(next_wake, result.next_wake_unix_ms);
                end = min_wake(end, result.end_unix_ms);
                book_keys.extend(result.book_keys);
                match result.truth {
                    PredicateTruth::True => {
                        return Ok(PredicateEvaluation {
                            truth: PredicateTruth::True,
                            suggestions: Vec::new(),
                            next_wake_unix_ms: next_wake,
                            end_unix_ms: end,
                            fresh_until_unix_ms: result.fresh_until_unix_ms,
                            book_keys,
                        });
                    }
                    PredicateTruth::Unknown => {
                        unknown = true;
                        suggestions.extend(result.suggestions);
                    }
                    PredicateTruth::False => {}
                }
            }
            Ok(PredicateEvaluation {
                truth: if unknown {
                    PredicateTruth::Unknown
                } else {
                    PredicateTruth::False
                },
                suggestions,
                next_wake_unix_ms: next_wake,
                end_unix_ms: end,
                fresh_until_unix_ms: None,
                book_keys,
            })
        }
        PredicateSpec::Not { predicate } => {
            let mut result = evaluate_predicate(
                predicate,
                task_state,
                own,
                decision_scope,
                facts,
                pool_specs,
                pool_values,
                time,
                timeline_events,
                reasons,
            )?;
            result.truth = match result.truth {
                PredicateTruth::True => PredicateTruth::False,
                PredicateTruth::False => PredicateTruth::True,
                PredicateTruth::Unknown => PredicateTruth::Unknown,
            };
            Ok(result)
        }
        PredicateSpec::Clock { schedule, missed } => {
            let (latest, next) = schedule_occurrences(schedule, time)?;
            // #477 CK-2 (register §1.516): the pair's latest dispatch serves, unless it never ran
            // or its failure paused the pair; then none did. Under a `not` too.
            let served = task_state.and_then(TaskRuntimeSnapshot::clock_served_unix_ms);
            let unserved = latest.filter(|occurrence| served.is_none_or(|last| last < *occurrence));
            // Workflow #361 R7: with `missed`, an unserved occurrence is due only before its
            // expiry. `latest` and `time.unix_ms` are the schedule's own coordinate shifted by
            // one and the same offset, so comparing them in Unix time is comparing them there.
            let (Some(occurrence), Some(missed)) = (unserved, missed) else {
                return Ok(PredicateEvaluation::known(unserved.is_some(), next));
            };
            let MissedSlotRule::SkipAfter { grace_ms } = *missed;
            let expiry = occurrence_expiry(occurrence, grace_ms)?;
            if time.unix_ms < expiry {
                let mut result = PredicateEvaluation::known(true, min_wake(next, Some(expiry)));
                result.fresh_until_unix_ms = Some(expiry);
                return Ok(result);
            }
            reasons.push(reason_with(
                Outcome::new(PolicyCode::ClockOccurrenceExpired)
                    .occurrence_unix_ms(occurrence)
                    .grace_ms(grace_ms),
                format!(
                    "clock occurrence {occurrence} was not served within its grace of {grace_ms} ms"
                ),
            ));
            Ok(PredicateEvaluation::known(false, next))
        }
        PredicateSpec::TimelineActive { event_id } => {
            let event = timeline_events.get(event_id.as_str()).ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "compiled timeline reference '{event_id}' is missing"
                ))
            })?;
            let applicable = facts.instances.iter().any(|instance| {
                scope_matches_instance(decision_scope, instance)
                    && scope_matches_instance(&event.scope, instance)
            });
            let availability = timeline_availability(event, time, applicable)?;
            if availability.state == EligibilityState::Unknown {
                reasons.push(reason(
                    PolicyCode::TimelineUnavailable,
                    format!("event '{event_id}' has no positive applicable interval"),
                ));
                let mut result = PredicateEvaluation::known(false, None);
                result.truth = PredicateTruth::Unknown;
                return Ok(result);
            }
            let window = availability.active_interval;
            let next = availability.next_wake_unix_ms;
            reasons.push(reason(
                PolicyCode::TimelineActive,
                format!(
                    "event '{event_id}' at {}: interval {window:?}; next boundary {next:?}",
                    time.unix_ms
                ),
            ));
            let mut result = PredicateEvaluation::known(window.is_some(), next);
            result.fresh_until_unix_ms = next;
            Ok(result)
        }
        PredicateSpec::ResourceProjection {
            pool_id,
            comparison,
            value,
        } => {
            let spec = pool_specs.get(pool_id.as_str()).ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "compiled catalog references missing pool '{pool_id}'"
                ))
            })?;
            // Workflow #522 BOOK-B4a-2: the booked value of a pool whose key has a row in force; the
            // freshness below stays its record's.
            let Some(reading) = pool_values.read(pool_id.as_str()) else {
                return Ok(PredicateEvaluation::unknown(resource_suggestion(
                    spec,
                    facts,
                    pool_values,
                    time,
                )));
            };
            let projected =
                project_pool_value(spec, reading.bound, &reading.snapshot, time.unix_ms)?;
            let projected = i64::try_from(projected).map_err(|_| {
                PolicyEvaluationError::overflow(format!(
                    "projected pool '{pool_id}' value exceeds i64"
                ))
            })?;
            // #386 CF-5: the pool's freshness ends at the earlier end of its reading's and of its
            // capacity fact's. #455 P2: a pool read from rows of a list, its list's.
            let mut fresh_until = min_wake(
                pool_record_times(spec, facts, pool_values.given()).and_then(|(_, expiry)| expiry),
                reading.bound.fresh_until(),
            );
            let truth = match value {
                ProjectionComparand::Constant(value) => {
                    compare_i64(projected, *comparison, *value)?
                }
                // #386 CF-5: the referenced fact of the pool's scope obeys its own expiry (a
                // projection has no `max_age_ms`); one that gives no integer makes the predicate
                // false with its reason and no wake, as for a `fact` predicate (CF-4).
                ProjectionComparand::Fact(reference) => {
                    match referenced_integer(facts, &spec.scope, reference, None, time)? {
                        Ok(referenced) => {
                            fresh_until = min_wake(fresh_until, referenced.fresh_until);
                            compare_with_reference(
                                &FactValue::Integer(projected),
                                *comparison,
                                referenced.value,
                                reference.offset,
                            )?
                        }
                        Err(problem) => {
                            reasons.push(reason_with(
                                Outcome::new(PolicyCode::FactReferenceUnavailable)
                                    .fact_key(reference.fact_key.as_str())
                                    .unknown_reason(UnknownReasonToken(problem)),
                                format!(
                                    "pool '{pool_id}' projection compares with '{}:{}' plus {}, which gives no integer: {}",
                                    scope_key(&spec.scope),
                                    reference.fact_key,
                                    reference.offset,
                                    unknown_token(problem)
                                ),
                            ));
                            return Ok(PredicateEvaluation::known(false, None));
                        }
                    }
                }
            };
            let mut result = PredicateEvaluation::known(
                truth,
                next_pool_projection_change(spec, reading.bound, &reading.snapshot, time.unix_ms)?,
            );
            if pool_values.reads_book(pool_id)
                && let ObservationRef::Fact { fact_key } = &spec.observation
            {
                result.book_keys.insert(fact_key.clone());
            }
            // #503 WAKE fix round 1: the pool's next step is when the evaluation reads it again,
            // which ends nothing; the end of the reading's freshness does.
            result.end_unix_ms = None;
            result.fresh_until_unix_ms = fresh_until;
            result.wake_at(fresh_until.and_then(|expiry| expiry.checked_add(1)));
            Ok(result)
        }
        PredicateSpec::Fact {
            scope,
            fact_key,
            comparison,
            value,
            max_age_ms,
            on_unknown,
        } => {
            // SS-5: an unknown fact makes the predicate unknown, or with `on_unknown: probe` gives
            // the probe's verdict. `expired_at` is the end of the reading's freshness when the
            // reading is past it.
            let mut unknown = |unknown_reason: UnknownReason, expired_at: Option<u64>| {
                unknown_fact(
                    *on_unknown,
                    scope,
                    fact_key,
                    unknown_reason,
                    expired_at,
                    task_state,
                    facts,
                    time,
                    timeline_events,
                    &mut *reasons,
                )
            };
            let observation = facts
                .facts
                .iter()
                .find(|fact| fact.scope == *scope && fact.fact_key == *fact_key);
            let Some(observation) = observation else {
                return unknown(UnknownReason::FactMissing, None);
            };
            if observation.confidence_milli == 0 {
                return unknown(UnknownReason::FactLowConfidence, None);
            }
            let max_age_expiration = max_age_ms
                .map(|max_age| {
                    observation
                        .observed_at_unix_ms
                        .checked_add(max_age)
                        .ok_or_else(|| {
                            PolicyEvaluationError::overflow(format!(
                                "fact '{}:{}' expiration overflowed",
                                scope_key(scope),
                                fact_key
                            ))
                        })
                })
                .transpose()?;
            let fresh_until = min_wake(max_age_expiration, observation.expires_at_unix_ms);
            if let Some(expiration) = fresh_until.filter(|expiration| time.unix_ms > *expiration) {
                let unknown_reason = if observation
                    .expires_at_unix_ms
                    .is_some_and(|expiration| time.unix_ms > expiration)
                {
                    UnknownReason::FactExpired
                } else {
                    UnknownReason::FactStale
                };
                return unknown(unknown_reason, Some(expiration));
            }
            // Workflow #522 BOOK-B4a-2: a key whose row stopped is unknown since its value was last
            // set, so a probe of it is owed again unless the task's own run was dispatched after;
            // one whose row is in force reads its booked value, as fresh as its record.
            let books = pool_values.given().books();
            if let Some(GivenBookState::Stopped { as_of_unix_ms }) = books.on(observation) {
                return unknown(UnknownReason::FactStale, Some(as_of_unix_ms));
            }
            let booked = books
                .booked(observation)
                .map(|(value, _)| FactValue::Integer(value));
            let observed = booked.as_ref().unwrap_or(&observation.value);
            // Workflow #355 D12: an observed kind the predicate does not compare makes this
            // predicate Unknown; it no longer fails the whole evaluation. #386 CF-4: a fact
            // reference compares integers, so the fact must hold one.
            let kind_matches = match value {
                FactComparand::Value(value) => fact_kind(observed) == fact_kind(value),
                FactComparand::Fact(_) => matches!(observed, FactValue::Integer(_)),
            };
            if !kind_matches {
                return unknown(UnknownReason::TypeMismatch, None);
            }
            let (truth, fresh_until) = match value {
                FactComparand::Value(value) => (
                    compare_fact_values(observed, *comparison, value)?,
                    fresh_until,
                ),
                // #386 CF-4: the referenced fact obeys the predicate's `max_age_ms` and its own
                // expiry; one that gives no integer makes the predicate false, with its reason
                // and no wake: its next reading wakes the scheduler, and no refresh is asked for.
                FactComparand::Fact(reference) => {
                    match referenced_integer(facts, scope, reference, *max_age_ms, time)? {
                        Ok(referenced) => (
                            compare_with_reference(
                                observed,
                                *comparison,
                                referenced.value,
                                reference.offset,
                            )?,
                            min_wake(fresh_until, referenced.fresh_until),
                        ),
                        Err(problem) => {
                            reasons.push(reason_with(
                                Outcome::new(PolicyCode::FactReferenceUnavailable)
                                    .fact_key(reference.fact_key.as_str())
                                    .unknown_reason(UnknownReasonToken(problem)),
                                format!(
                                    "fact '{}:{fact_key}' compares with '{}' plus {}, which gives no integer: {}",
                                    scope_key(scope),
                                    reference.fact_key,
                                    reference.offset,
                                    unknown_token(problem)
                                ),
                            ));
                            return Ok(PredicateEvaluation::known(false, None));
                        }
                    }
                }
            };
            let mut result = PredicateEvaluation::known(
                truth,
                fresh_until
                    .and_then(|expiration| expiration.checked_add(1))
                    .filter(|expiration| *expiration > time.unix_ms),
            );
            result.fresh_until_unix_ms = fresh_until;
            if booked.is_some() {
                result.book_keys.insert(fact_key.clone());
            }
            Ok(result)
        }
        PredicateSpec::RecordDeadline {
            scope,
            fact_key,
            timestamp_field,
            within_ms,
            max_age_ms,
        } => {
            let observation = facts
                .facts
                .iter()
                .find(|fact| fact.scope == *scope && fact.fact_key == *fact_key);
            let Some(observation) = observation else {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: scope.clone(),
                    fact_key: fact_key.clone(),
                    reason: "fact_missing".to_owned(),
                }));
            };
            if observation.confidence_milli == 0 {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: scope.clone(),
                    fact_key: fact_key.clone(),
                    reason: "fact_low_confidence".to_owned(),
                }));
            }
            let max_age_expiration = max_age_ms
                .map(|max_age| {
                    observation
                        .observed_at_unix_ms
                        .checked_add(max_age)
                        .ok_or_else(|| {
                            PolicyEvaluationError::overflow(format!(
                                "fact '{}:{}' expiration overflowed",
                                scope_key(scope),
                                fact_key
                            ))
                        })
                })
                .transpose()?;
            let fresh_until = min_wake(max_age_expiration, observation.expires_at_unix_ms);
            if fresh_until.is_some_and(|expiration| time.unix_ms > expiration) {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: scope.clone(),
                    fact_key: fact_key.clone(),
                    reason: if observation
                        .expires_at_unix_ms
                        .is_some_and(|expiration| time.unix_ms > expiration)
                    {
                        "fact_expired".to_owned()
                    } else {
                        "fact_stale".to_owned()
                    },
                }));
            }
            let FactValue::RecordList(records) = &observation.value else {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: scope.clone(),
                    fact_key: fact_key.clone(),
                    reason: SharedCode::TypeMismatch.as_str().to_owned(),
                }));
            };
            let cutoff = time.unix_ms.checked_add(*within_ms).ok_or_else(|| {
                PolicyEvaluationError::overflow(format!(
                    "record deadline window for '{}:{}' overflowed",
                    scope_key(scope),
                    fact_key
                ))
            })?;
            let mut actionable = false;
            let mut next_wake = fresh_until
                .and_then(|expiration| expiration.checked_add(1))
                .filter(|expiration| *expiration > time.unix_ms);
            for record in records {
                let Some(value) = record.get(timestamp_field) else {
                    return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                        scope: scope.clone(),
                        fact_key: fact_key.clone(),
                        reason: "field_missing".to_owned(),
                    }));
                };
                let FactScalar::TimestampMs(deadline) = value else {
                    return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                        scope: scope.clone(),
                        fact_key: fact_key.clone(),
                        reason: SharedCode::TypeMismatch.as_str().to_owned(),
                    }));
                };
                if *deadline > time.unix_ms && *deadline <= cutoff {
                    actionable = true;
                    next_wake = min_wake(next_wake, deadline.checked_add(1));
                } else if *deadline > cutoff {
                    next_wake = min_wake(next_wake, deadline.checked_sub(*within_ms));
                }
            }
            let mut result = PredicateEvaluation::known(actionable, next_wake);
            result.fresh_until_unix_ms = fresh_until;
            Ok(result)
        }
        // Workflow #405 W1: true once the time the fact holds plus `offset_ms` has come. A fact
        // that gives no time makes it false, not unknown: the time is a package's output, so no
        // fact refresh is asked for.
        PredicateSpec::FactTimeReached {
            scope,
            fact_key,
            offset_ms,
            max_age_ms,
            once_per_reading,
        } => {
            let FactTimeReading {
                at,
                fresh_until,
                observed_at,
            } = match fact_time(facts, scope, fact_key, *max_age_ms, time)? {
                Ok(reading) => reading,
                Err(problem) => {
                    reasons.push(reason_with(
                        Outcome::new(PolicyCode::FactTimeUnavailable)
                            .fact_key(fact_key.as_str())
                            .fact_time_problem(problem),
                        format!(
                            "fact '{}:{fact_key}' gives no time: {problem}",
                            scope_key(scope)
                        ),
                    ));
                    return Ok(PredicateEvaluation::known(false, None));
                }
            };
            // Signed, without overflow; a target before the epoch counts as 0.
            let target = at.saturating_add_signed(*offset_ms);
            // SCH-M CF-1: a time this task's latest successful run already served is false
            // until a newer reading, with no wake: the next reading wakes the scheduler.
            if *once_per_reading == Some(true)
                && let Some(served_by) = reading_served_by(task_state, target, observed_at)
            {
                reasons.push(reason_with(
                    Outcome::new(PolicyCode::FactTimeServed)
                        .fact_key(fact_key.as_str())
                        .served_by_dispatch_unix_ms(served_by),
                    format!(
                        "fact '{}:{fact_key}' holds {at}, observed at {observed_at}; the run dispatched at {served_by} served it",
                        scope_key(scope)
                    ),
                ));
                return Ok(PredicateEvaluation::known(false, None));
            }
            let freshness_wake = fresh_until
                .and_then(|expiration| expiration.checked_add(1))
                .filter(|expiration| *expiration > time.unix_ms);
            if time.unix_ms >= target {
                let mut result = PredicateEvaluation::known(true, freshness_wake);
                result.fresh_until_unix_ms = fresh_until;
                return Ok(result);
            }
            reasons.push(reason_with(
                Outcome::new(PolicyCode::FactTimePending)
                    .fact_key(fact_key.as_str())
                    .next_eligible_unix_ms(target),
                format!(
                    "fact '{}:{fact_key}' holds {at}; with offset {offset_ms} ms the time comes at {target}",
                    scope_key(scope)
                ),
            ));
            let mut result =
                PredicateEvaluation::known(false, min_wake(Some(target), freshness_wake));
            result.fresh_until_unix_ms = fresh_until;
            Ok(result)
        }
        PredicateSpec::DependencyCompleted {
            task_id,
            terminal_states,
            since_own_run,
        } => {
            // Workflow #411 P19: the task itself is read from its own last result, which no
            // reset clears; another task as the resets leave it.
            let named = |state: &&TaskRuntimeSnapshot| {
                state.task_id == *task_id
                    && scope_instance_id(decision_scope)
                        .is_some_and(|instance_id| state.instance_id == instance_id)
            };
            let state = task_state
                .filter(named)
                .or_else(|| facts.tasks.iter().find(named));
            let Some(terminal_state) = state.and_then(|state| state.terminal_state) else {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: decision_scope.clone(),
                    fact_key: format!("task.{task_id}.terminal_state"),
                    reason: "dependency_state_missing".to_owned(),
                }));
            };
            if !terminal_states.contains(&terminal_state) {
                return Ok(PredicateEvaluation::known(false, None));
            }
            // SCH-M CF-1: an edge is served once this task ran successfully since the
            // predecessor's latest dispatch; a failed own run leaves it due.
            if *since_own_run == Some(true)
                && let (Some(own), Some(predecessor)) = (task_state, state)
                && dependency_served(own, predecessor)
            {
                reasons.push(reason_with(
                    Outcome::new(PolicyCode::DependencyAlreadyServed)
                        .task_id(own.task_id.as_str())
                        .predecessor_task_id(task_id.as_str()),
                    format!(
                        "task '{}' ran successfully at {:?}, since the latest dispatch of '{task_id}' at {:?}",
                        own.task_id,
                        own.last_dispatched_unix_ms,
                        predecessor.last_dispatched_unix_ms
                    ),
                ));
                return Ok(PredicateEvaluation::known(false, None));
            }
            Ok(PredicateEvaluation::known(true, None))
        }
        // The coordinator's ruling of 12-20: false once the pair's latest run settled as a success
        // in the current activity window, whatever its outcome key, read as the window result
        // before `feedback_stop` reads it; true otherwise (never run, failed, cancelled, settled in
        // another window, no window open). False, it wakes at the window's end, when the next
        // window may begin; it names no time of its own.
        PredicateSpec::OncePerWindow {} => {
            let Some(window) = own.succeeded_in() else {
                return Ok(PredicateEvaluation::known(true, None));
            };
            let mut result = PredicateEvaluation::known(false, Some(window.until_unix_ms));
            result.fresh_until_unix_ms = window.until_unix_ms.checked_sub(1);
            Ok(result)
        }
        PredicateSpec::Outcome {
            task_id,
            outcome_key,
            comparison,
            value,
        } => {
            let observation = facts.outcomes.iter().find(|outcome| {
                outcome.task_id == *task_id
                    && outcome.outcome_key == *outcome_key
                    && scope_instance_id(decision_scope)
                        .is_some_and(|instance_id| outcome.instance_id == instance_id)
            });
            let Some(observation) = observation else {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: decision_scope.clone(),
                    fact_key: format!("outcome.{task_id}.{outcome_key}"),
                    reason: "outcome_missing".to_owned(),
                }));
            };
            if observation
                .expires_at_unix_ms
                .is_some_and(|expiry| time.unix_ms > expiry)
            {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: decision_scope.clone(),
                    fact_key: format!("outcome.{task_id}.{outcome_key}"),
                    reason: "outcome_expired".to_owned(),
                }));
            }
            if fact_kind(&observation.value) != fact_kind(value) {
                return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
                    scope: decision_scope.clone(),
                    fact_key: format!("outcome.{task_id}.{outcome_key}"),
                    reason: SharedCode::TypeMismatch.as_str().to_owned(),
                }));
            }
            let mut result = PredicateEvaluation::known(
                compare_fact_values(&observation.value, *comparison, value)?,
                observation
                    .expires_at_unix_ms
                    .and_then(|expiry| expiry.checked_add(1)),
            );
            result.fresh_until_unix_ms = observation.expires_at_unix_ms;
            Ok(result)
        }
    }
}

/// SS-5 (`contracts/scheduling/README.md`, "Self-read fact probe"): a `fact` predicate whose fact
/// at (`scope`, `fact_key`) is unknown for `unknown_reason`. Without `on_unknown` the predicate is
/// unknown, with the suggestion that asks for a reading, as before. With `on_unknown: probe` the
/// fact is one the task's own package reads, so no reading is asked for:
///
/// - the fact's unknown period began at the later of the latest occurrence, at or before the
///   evaluation, of a timeline reset that clears the key in this scope, and `expired_at`, the end
///   of the freshness of a reading that is past it (neither: the key was never cleared); Workflow
///   #522 BOOK-B4a-2: for a key whose resource book row stopped, when its value was last set;
/// - the task served the period when its own latest run (`task_state`, which no reset clears)
///   succeeded and was dispatched after that start (or at all, when there is none): then the
///   predicate is false, no wake, until a reading, a reset or an expiry begins a new period;
/// - otherwise it is true: the task is admitted, and its run reads the fact.
///
/// Either way the decision carries `fact_probe`, with `served_by_dispatch_unix_ms` when served.
#[allow(clippy::too_many_arguments)]
fn unknown_fact(
    on_unknown: Option<FactUnknownRule>,
    scope: &ScopeSelector,
    fact_key: &str,
    unknown_reason: UnknownReason,
    expired_at: Option<u64>,
    task_state: Option<&TaskRuntimeSnapshot>,
    facts: &EvaluationFacts,
    time: EvaluationTime,
    timeline_events: &BTreeMap<&str, &TimelineEvent>,
    reasons: &mut Vec<DecisionReason>,
) -> PolicyEvaluationResult<PredicateEvaluation> {
    let Some(FactUnknownRule::Probe) = on_unknown else {
        return Ok(PredicateEvaluation::unknown(DetectionSuggestion {
            scope: scope.clone(),
            fact_key: fact_key.to_owned(),
            reason: unknown_token(unknown_reason).to_owned(),
        }));
    };
    let mut period_start = expired_at;
    for event in timeline_events.values() {
        if event.invalidates_fact_prefixes.is_empty()
            || !scope_covers(&event.scope, scope, &facts.instances)
            || !event.invalidates_key(fact_key)
        {
            continue;
        }
        if let Some(latest) = invalidation_occurrences(event, time)?.0 {
            period_start = Some(period_start.map_or(latest, |start| start.max(latest)));
        }
    }
    let served_by = task_state
        .filter(|state| state.terminal_state == Some(TaskTerminalState::Succeeded))
        .and_then(|state| state.last_dispatched_unix_ms)
        .filter(|dispatched| period_start.is_none_or(|start| *dispatched > start));
    let outcome = Outcome::new(PolicyCode::FactProbe)
        .fact_key(fact_key)
        .unknown_reason(UnknownReasonToken(unknown_reason));
    let period = period_start.map_or_else(
        || "it was never cleared".to_owned(),
        |start| format!("its unknown period began after {start}"),
    );
    let fact = format!(
        "fact '{}:{fact_key}' is unknown ({}); {period}",
        scope_key(scope),
        unknown_token(unknown_reason)
    );
    Ok(match served_by {
        Some(served_by) => {
            reasons.push(reason_with(
                outcome.served_by_dispatch_unix_ms(served_by),
                format!("{fact}; the task's run dispatched at {served_by} served the probe"),
            ));
            PredicateEvaluation::known(false, None)
        }
        None => {
            reasons.push(reason_with(
                outcome,
                format!("{fact}; the task is admitted to read it"),
            ));
            PredicateEvaluation::known(true, None)
        }
    })
}

fn scope_instance_id(scope: &ScopeSelector) -> Option<&str> {
    match scope {
        ScopeSelector::Instance { instance_id } => Some(instance_id),
        ScopeSelector::Server { .. } | ScopeSelector::Game { .. } => None,
    }
}

/// The reading a pool without a value asks for: its fact's key (#455 P2: a pool read from rows of
/// a list, the list's key), with its unknown reason as the evaluation's pool values name it
/// ([`PoolValues::unknown_reason`]; #477 LF-1: `fact_stale` after a run handed a `run_cap`).
fn resource_suggestion(
    pool: &PoolSpec,
    facts: &EvaluationFacts,
    values: &PoolValues<'_>,
    time: EvaluationTime,
) -> DetectionSuggestion {
    let fact_key = match &pool.observation {
        ObservationRef::Fact { fact_key } | ObservationRef::ListRows { fact_key, .. } => fact_key,
        ObservationRef::Outcome {
            task_id,
            outcome_key,
        } => {
            return capacity_suggestion(pool, facts, time).unwrap_or_else(|| DetectionSuggestion {
                scope: pool.scope.clone(),
                fact_key: format!("outcome.{task_id}.{outcome_key}"),
                reason: "resource_outcome_missing".to_owned(),
            });
        }
    };
    match values.unknown_reason(pool, facts, time) {
        Some(unknown_reason) => DetectionSuggestion {
            scope: pool.scope.clone(),
            fact_key: fact_key.clone(),
            reason: unknown_token(unknown_reason).to_owned(),
        },
        None => capacity_suggestion(pool, facts, time).unwrap_or_else(|| DetectionSuggestion {
            scope: pool.scope.clone(),
            fact_key: fact_key.clone(),
            reason: "resource_observation_missing".to_owned(),
        }),
    }
}

/// #386 CF-5: a pool whose capacity fact gives no capacity has no value: its unknown value asks
/// for a reading of that fact, in the pool's scope, with the fact's unknown reason (as a
/// predicate on the fact itself does). `None` for a constant capacity and for a capacity read.
fn capacity_suggestion(
    pool: &PoolSpec,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> Option<DetectionSuggestion> {
    let PoolCapacity::Fact(reference) = &pool.capacity else {
        return None;
    };
    let unknown_reason = pool_bound(pool, facts, time).err()?;
    Some(DetectionSuggestion {
        scope: pool.scope.clone(),
        fact_key: reference.fact_key.clone(),
        reason: unknown_token(unknown_reason).to_owned(),
    })
}

/// Workflow #390 POOL-1: why a `ledger_fact` pool has no value at `time`, as the unknown reason
/// of the fact it observes in its own scope: none, a confidence below the pool's minimum, an
/// expired record, or a value that is not an integer within `0..=capacity` (#386 CF-5: any
/// non-negative integer for a capacity read from a fact, which a reading may exceed). A reading
/// of the key resets the pool's base, so the pool's unknown value asks for a reading as a
/// predicate on the fact itself does (D2 model §3.3). `None` for a static snapshot pool, which
/// no reading supplies, and for a usable record the caller's pool values do not hold.
fn live_pool_unknown_reason(
    pool: &PoolSpec,
    fact_key: &str,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> Option<UnknownReason> {
    let crate::PoolValueSource::LedgerFact {
        minimum_confidence_milli,
    } = pool.value_source
    else {
        return None;
    };
    let Some(fact) = facts
        .facts
        .iter()
        .find(|fact| fact.scope == pool.scope && fact.fact_key == fact_key)
    else {
        return Some(UnknownReason::FactMissing);
    };
    if fact.confidence_milli < minimum_confidence_milli {
        Some(UnknownReason::FactLowConfidence)
    } else if fact
        .expires_at_unix_ms
        .is_some_and(|expiry| time.unix_ms > expiry)
    {
        Some(UnknownReason::FactExpired)
    } else if !matches!(fact.value, FactValue::Integer(value) if usable_pool_reading(pool, value)) {
        Some(UnknownReason::TypeMismatch)
    } else {
        None
    }
}

/// The value of the pool `spec` at `now`: its snapshot projected by its regeneration rule, held
/// to the capacity `bound`. #386 CF-5: a snapshot above a capacity read from its fact stays as
/// read (an amount can exceed its cap) and does not regenerate; above a constant capacity it is
/// refused, as before.
pub(crate) fn project_pool_value(
    spec: &PoolSpec,
    bound: PoolBound,
    snapshot: &PoolValueSnapshot,
    now: u64,
) -> PolicyEvaluationResult<u64> {
    let capacity = bound.capacity();
    if snapshot.value > capacity {
        if matches!(bound, PoolBound::Read { .. }) {
            return Ok(snapshot.value);
        }
        return Err(PolicyEvaluationError::invalid(format!(
            "pool '{}' value {} exceeds capacity {capacity}",
            spec.id, snapshot.value
        )));
    }
    let PoolProjection::Regenerating(projection) = &spec.projection else {
        return Ok(snapshot.value);
    };
    let elapsed = now.saturating_sub(snapshot.observed_at_unix_ms);
    let periods = elapsed / projection.per_ms;
    let regenerated = periods.checked_mul(projection.amount).ok_or_else(|| {
        PolicyEvaluationError::overflow(format!(
            "pool '{}' projection multiplication overflowed",
            spec.id
        ))
    })?;
    Ok(snapshot.value.saturating_add(regenerated).min(capacity))
}

fn next_pool_projection_change(
    spec: &PoolSpec,
    bound: PoolBound,
    snapshot: &PoolValueSnapshot,
    now: u64,
) -> PolicyEvaluationResult<Option<u64>> {
    let PoolProjection::Regenerating(projection) = &spec.projection else {
        return Ok(None);
    };
    if projection.amount == 0 || project_pool_value(spec, bound, snapshot, now)? >= bound.capacity()
    {
        return Ok(None);
    }
    let elapsed = now.saturating_sub(snapshot.observed_at_unix_ms);
    let next_period = elapsed
        .checked_div(projection.per_ms)
        .and_then(|period| period.checked_add(1))
        .ok_or_else(|| {
            PolicyEvaluationError::overflow(format!(
                "pool '{}' next projection period overflowed",
                spec.id
            ))
        })?;
    let offset = next_period.checked_mul(projection.per_ms).ok_or_else(|| {
        PolicyEvaluationError::overflow(format!(
            "pool '{}' next projection offset overflowed",
            spec.id
        ))
    })?;
    snapshot
        .observed_at_unix_ms
        .checked_add(offset)
        .map(Some)
        .ok_or_else(|| {
            PolicyEvaluationError::overflow(format!(
                "pool '{}' next projection time overflowed",
                spec.id
            ))
        })
}

fn compare_fact_values(
    actual: &FactValue,
    comparison: Comparison,
    expected: &FactValue,
) -> PolicyEvaluationResult<bool> {
    match comparison {
        Comparison::Eq | Comparison::NotEq => {
            if fact_kind(actual) != fact_kind(expected) {
                return Err(PolicyEvaluationError::type_mismatch(format!(
                    "cannot compare {} with {}",
                    fact_kind(actual),
                    fact_kind(expected)
                )));
            }
            let equal = actual == expected;
            Ok(if comparison == Comparison::Eq {
                equal
            } else {
                !equal
            })
        }
        Comparison::Contains => match (actual, expected) {
            (FactValue::String(actual), FactValue::String(expected)) => {
                Ok(actual.contains(expected))
            }
            (FactValue::RecordList(actual), FactValue::RecordList(expected))
                if expected.len() == 1 =>
            {
                Ok(actual.contains(&expected[0]))
            }
            _ => Err(PolicyEvaluationError::type_mismatch(
                "contains requires strings or a one-record list needle",
            )),
        },
        Comparison::LessThan
        | Comparison::LessThanOrEqual
        | Comparison::GreaterThan
        | Comparison::GreaterThanOrEqual => {
            let (actual, expected) = comparable_i128(actual, expected)?;
            compare_ordered(actual, comparison, expected)
        }
    }
}

fn comparable_i128(
    actual: &FactValue,
    expected: &FactValue,
) -> PolicyEvaluationResult<(i128, i128)> {
    match (actual, expected) {
        (FactValue::Integer(actual), FactValue::Integer(expected)) => {
            Ok((i128::from(*actual), i128::from(*expected)))
        }
        (FactValue::TimestampMs(actual), FactValue::TimestampMs(expected))
        | (FactValue::DurationMs(actual), FactValue::DurationMs(expected)) => {
            Ok((i128::from(*actual), i128::from(*expected)))
        }
        _ => Err(PolicyEvaluationError::type_mismatch(format!(
            "ordered comparison requires matching numeric fact kinds, got {} and {}",
            fact_kind(actual),
            fact_kind(expected)
        ))),
    }
}

fn compare_i64(actual: i64, comparison: Comparison, expected: i64) -> PolicyEvaluationResult<bool> {
    match comparison {
        Comparison::Eq => Ok(actual == expected),
        Comparison::NotEq => Ok(actual != expected),
        Comparison::LessThan => Ok(actual < expected),
        Comparison::LessThanOrEqual => Ok(actual <= expected),
        Comparison::GreaterThan => Ok(actual > expected),
        Comparison::GreaterThanOrEqual => Ok(actual >= expected),
        Comparison::Contains => Err(PolicyEvaluationError::type_mismatch(
            "contains is invalid for resource projections",
        )),
    }
}

fn compare_ordered(
    actual: i128,
    comparison: Comparison,
    expected: i128,
) -> PolicyEvaluationResult<bool> {
    match comparison {
        Comparison::LessThan => Ok(actual < expected),
        Comparison::LessThanOrEqual => Ok(actual <= expected),
        Comparison::GreaterThan => Ok(actual > expected),
        Comparison::GreaterThanOrEqual => Ok(actual >= expected),
        _ => Err(PolicyEvaluationError::type_mismatch(
            "comparison is not ordered",
        )),
    }
}

/// Workflow #405 W1: a fact's usable time: the time it holds (`at`), the end of its freshness
/// and (SCH-M CF-1) when the reading was observed.
struct FactTimeReading {
    at: u64,
    fresh_until: Option<u64>,
    observed_at: u64,
}

/// SCH-M CF-1 (`once_per_reading`): the dispatch of this task's latest run when that run
/// succeeded and was dispatched at or after max(`target`, `observed_at`), so it served the
/// reading's time. Workflow #411 P19: `task_state` is the task's own last result, which no
/// timeline reset clears.
fn reading_served_by(
    task_state: Option<&TaskRuntimeSnapshot>,
    target: u64,
    observed_at: u64,
) -> Option<u64> {
    task_state
        .filter(|state| state.terminal_state == Some(TaskTerminalState::Succeeded))
        .and_then(|state| state.last_dispatched_unix_ms)
        .filter(|dispatched| *dispatched >= target.max(observed_at))
}

/// SCH-M CF-1 (`since_own_run`): whether this task's latest run served the predecessor's
/// latest terminal. It did when it was dispatched, not before the predecessor's latest
/// dispatch, and succeeded; a task with no admitted dispatch, one dispatched before the
/// predecessor's latest dispatch, or one whose latest run did not succeed has not.
fn dependency_served(own: &TaskRuntimeSnapshot, predecessor: &TaskRuntimeSnapshot) -> bool {
    let Some(own_dispatched) = own.last_dispatched_unix_ms else {
        return false;
    };
    let dispatched_before = predecessor
        .last_dispatched_unix_ms
        .is_some_and(|predecessor_dispatched| own_dispatched < predecessor_dispatched);
    !dispatched_before && own.terminal_state == Some(TaskTerminalState::Succeeded)
}

/// Workflow #405 W1: the time the fact at (`scope`, `fact_key`) holds and the end of its
/// freshness, read with `fact`'s rules (missing, confidence 0, `max_age_ms`, its own expiry), or
/// why it gives no time.
fn fact_time(
    facts: &EvaluationFacts,
    scope: &ScopeSelector,
    fact_key: &str,
    max_age_ms: Option<u64>,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Result<FactTimeReading, FactTimeProblem>> {
    let Some(observation) = facts
        .facts
        .iter()
        .find(|fact| fact.scope == *scope && fact.fact_key == fact_key)
    else {
        return Ok(Err(FactTimeProblem::Missing));
    };
    if observation.confidence_milli == 0 {
        return Ok(Err(FactTimeProblem::LowConfidence));
    }
    let max_age_expiration = max_age_ms
        .map(|max_age| {
            observation
                .observed_at_unix_ms
                .checked_add(max_age)
                .ok_or_else(|| {
                    PolicyEvaluationError::overflow(format!(
                        "fact '{}:{}' expiration overflowed",
                        scope_key(scope),
                        fact_key
                    ))
                })
        })
        .transpose()?;
    let fresh_until = min_wake(max_age_expiration, observation.expires_at_unix_ms);
    if fresh_until.is_some_and(|expiration| time.unix_ms > expiration) {
        return Ok(Err(
            if observation
                .expires_at_unix_ms
                .is_some_and(|expiration| time.unix_ms > expiration)
            {
                FactTimeProblem::Expired
            } else {
                FactTimeProblem::Stale
            },
        ));
    }
    let FactValue::TimestampMs(at) = &observation.value else {
        return Ok(Err(FactTimeProblem::NotATime));
    };
    Ok(Ok(FactTimeReading {
        at: *at,
        fresh_until,
        observed_at: observation.observed_at_unix_ms,
    }))
}

/// #386 CF-4: the integer the fact a reference names holds, and the end of its freshness.
struct ReferencedInteger {
    value: i64,
    fresh_until: Option<u64>,
}

/// #386 CF-4: the fact `reference` names, in the predicate's `scope`, read with `fact`'s rules
/// (missing, confidence 0, the predicate's `max_age_ms`, its own expiry) and holding an integer;
/// or why it gives none, as an `unknown_reason` token.
fn referenced_integer(
    facts: &EvaluationFacts,
    scope: &ScopeSelector,
    reference: &FactReference,
    max_age_ms: Option<u64>,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Result<ReferencedInteger, UnknownReason>> {
    let Some(observation) = facts
        .facts
        .iter()
        .find(|fact| fact.scope == *scope && fact.fact_key == reference.fact_key)
    else {
        return Ok(Err(UnknownReason::FactMissing));
    };
    if observation.confidence_milli == 0 {
        return Ok(Err(UnknownReason::FactLowConfidence));
    }
    let max_age_expiration = max_age_ms
        .map(|max_age| {
            observation
                .observed_at_unix_ms
                .checked_add(max_age)
                .ok_or_else(|| {
                    PolicyEvaluationError::overflow(format!(
                        "fact '{}:{}' expiration overflowed",
                        scope_key(scope),
                        reference.fact_key
                    ))
                })
        })
        .transpose()?;
    let fresh_until = min_wake(max_age_expiration, observation.expires_at_unix_ms);
    if fresh_until.is_some_and(|expiration| time.unix_ms > expiration) {
        return Ok(Err(
            if observation
                .expires_at_unix_ms
                .is_some_and(|expiration| time.unix_ms > expiration)
            {
                UnknownReason::FactExpired
            } else {
                UnknownReason::FactStale
            },
        ));
    }
    let FactValue::Integer(value) = observation.value else {
        return Ok(Err(UnknownReason::TypeMismatch));
    };
    Ok(Ok(ReferencedInteger { value, fresh_until }))
}

/// #386 CF-4: the integer `actual` compared with `referenced + offset`; the sum is taken in
/// `i128`, so it never overflows.
fn compare_with_reference(
    actual: &FactValue,
    comparison: Comparison,
    referenced: i64,
    offset: i64,
) -> PolicyEvaluationResult<bool> {
    let FactValue::Integer(actual) = actual else {
        return Err(PolicyEvaluationError::type_mismatch(format!(
            "a fact reference compares integers, got {}",
            fact_kind(actual)
        )));
    };
    let actual = i128::from(*actual);
    let expected = i128::from(referenced) + i128::from(offset);
    match comparison {
        Comparison::Eq => Ok(actual == expected),
        Comparison::NotEq => Ok(actual != expected),
        Comparison::LessThan
        | Comparison::LessThanOrEqual
        | Comparison::GreaterThan
        | Comparison::GreaterThanOrEqual => compare_ordered(actual, comparison, expected),
        Comparison::Contains => Err(PolicyEvaluationError::type_mismatch(
            "contains is invalid for a fact reference",
        )),
    }
}

fn fact_kind(value: &FactValue) -> &'static str {
    match value {
        FactValue::Boolean(_) => "boolean",
        FactValue::Integer(_) => "integer",
        FactValue::String(_) => "string",
        FactValue::TimestampMs(_) => "timestamp_ms",
        FactValue::DurationMs(_) => "duration_ms",
        FactValue::RecordList(_) => "record_list",
    }
}

pub(crate) fn scope_matches_instance(scope: &ScopeSelector, instance: &InstanceSnapshot) -> bool {
    scope_matches_identity(
        scope,
        &instance.instance_id,
        &instance.server_id,
        &instance.game_id,
    )
}

fn scope_matches_identity(scope: &ScopeSelector, instance: &str, server: &str, game: &str) -> bool {
    match scope {
        ScopeSelector::Instance { instance_id } => instance_id == instance,
        ScopeSelector::Server { server_id } => server_id == server,
        ScopeSelector::Game { game_id } => game_id == game,
    }
}

fn timeline_availability(
    event: &TimelineEvent,
    time: EvaluationTime,
    applicable: bool,
) -> PolicyEvaluationResult<TimelineAvailability> {
    if !applicable || event.duration_ms == 0 {
        return Ok(TimelineAvailability {
            state: EligibilityState::Unknown,
            active_interval: None,
            next_wake_unix_ms: None,
        });
    }
    let window = timeline_window(event, time)?;
    Ok(TimelineAvailability {
        state: if window.active.is_some() {
            EligibilityState::True
        } else {
            EligibilityState::False
        },
        active_interval: window.active,
        next_wake_unix_ms: window.next_wake,
    })
}

/// Resolves a V2 event on the same clock path as clock predicates. All boundaries
/// are Unix milliseconds, including the clipped interval carried into admission.
struct TimelineWindow {
    active: Option<(u64, u64)>,
    next_wake: Option<u64>,
}

fn timeline_window(
    event: &TimelineEvent,
    time: EvaluationTime,
) -> PolicyEvaluationResult<TimelineWindow> {
    let validity = event.validity.as_ref().ok_or_else(|| {
        PolicyEvaluationError::invalid("timeline_active requires explicit V2 validity")
    })?;
    if event.duration_ms == 0
        || validity
            .until_unix_ms
            .0
            .is_some_and(|until| time.unix_ms >= until)
    {
        return Ok(TimelineWindow {
            active: None,
            next_wake: None,
        });
    }
    let (latest, next) = schedule_occurrences(&event.schedule, time)?;
    if next.is_none() && !matches!(event.schedule, ClockSchedule::At { .. }) {
        return Err(PolicyEvaluationError::overflow(
            "timeline next occurrence is outside Unix time",
        ));
    }
    let mut wake = (validity.from_unix_ms > time.unix_ms).then_some(validity.from_unix_ms);
    wake = min_wake(wake, validity.until_unix_ms.0);
    wake = min_wake(
        wake,
        next.filter(|next| {
            *next >= validity.from_unix_ms
                && validity.until_unix_ms.0.is_none_or(|until| *next < until)
        }),
    );
    let mut active = None;
    if let Some(occurrence) = latest {
        let end = occurrence.checked_add(event.duration_ms).ok_or_else(|| {
            PolicyEvaluationError::overflow(format!(
                "timeline event '{}' duration overflowed",
                event.id
            ))
        })?;
        let start = occurrence.max(validity.from_unix_ms);
        let end = validity.until_unix_ms.0.map_or(end, |until| end.min(until));
        if start < end && time.unix_ms < end {
            wake = min_wake(wake, Some(end));
            if time.unix_ms >= start {
                active = Some((start, end));
            }
        }
    }
    Ok(TimelineWindow {
        active,
        next_wake: wake,
    })
}

/// Interval clocks shorter than this come due too often to be traced one slot at a time.
const CLOCK_SLOT_MIN_INTERVAL_MS: u64 = 3_600_000;
/// Workflow #372 K4: the lapse pass reads occurrences at most this long before the evaluation.
const CLOCK_SLOT_LAPSE_LOOKBACK_MS: u64 = 48 * 3_600_000;
/// Workflow #372 K4: the lapse pass reads at most this many occurrences of one pair.
const CLOCK_SLOT_LAPSE_LIMIT: usize = 32;

/// The clock slots of one (task, instance) pair at one evaluation time. In memory only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSlotView {
    /// The greatest clock occurrence the pair has not served yet.
    pub due_occurrence: Option<u64>,
    /// The least next occurrence over the same clocks.
    pub next_occurrence: Option<u64>,
}

/// Reads the clock predicates of `task.trigger` with the trigger's own due rule: an occurrence
/// is due when the pair has no dispatch, or its last dispatch precedes the occurrence (#477 CK-2:
/// or left it owed, [`TaskRuntimeSnapshot::clock_served_unix_ms`]), and, for a clock with
/// `missed` (Workflow #361 R7), the evaluation is before the occurrence's
/// grace ran out. Every `clock` reached through `all` and `any` counts. A `not` subtree and
/// every other predicate kind are ignored. `state` is the pair's runtime snapshot.
///
/// Returns `None` when no clock counts, or when a counted clock is an interval shorter than one
/// hour. Otherwise the view holds the greatest due occurrence and the least next occurrence.
pub fn clock_slot_view(
    task: &TaskSpec,
    state: Option<&TaskRuntimeSnapshot>,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Option<ClockSlotView>> {
    let Some(clocks) = counted_clocks(&task.trigger) else {
        return Ok(None);
    };
    let served = state.and_then(TaskRuntimeSnapshot::clock_served_unix_ms);
    let mut view = ClockSlotView {
        due_occurrence: None,
        next_occurrence: None,
    };
    for clock in clocks {
        let (latest, next) = schedule_occurrences(clock.schedule, time)?;
        let mut due = latest.filter(|occurrence| served.is_none_or(|last| last < *occurrence));
        if let (Some(occurrence), Some(MissedSlotRule::SkipAfter { grace_ms })) =
            (due, clock.missed)
            && occurrence_expiry(occurrence, *grace_ms)? <= time.unix_ms
        {
            due = None;
        }
        view.due_occurrence = view.due_occurrence.max(due);
        view.next_occurrence = min_wake(view.next_occurrence, next);
    }
    Ok(Some(view))
}

/// How an occurrence the pair did not serve was lost (Workflow #372 K4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockSlotLapseKind {
    /// The grace of its clock's `missed` rule ran out before the next occurrence came.
    Expired { grace_ms: u64 },
    /// A later occurrence came, inside its grace or without one, and absorbed it.
    Superseded,
}

/// One unserved occurrence of a pair that is no longer due (Workflow #372 K4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSlotLapse {
    pub occurrence_unix_ms: u64,
    /// The next occurrence over the counted clocks after this one (O′); for a superseded
    /// occurrence, the one that absorbed it. `None` when no clock occurs again.
    pub next_occurrence_unix_ms: Option<u64>,
    pub kind: ClockSlotLapseKind,
}

/// Workflow #372 K4: the occurrences of the pair's counted clocks (as `clock_slot_view` counts
/// them) that the pair has not served and that are lost at `time`, newest first. Only a pair
/// with a dispatch history has any. The occurrences read are those after its last dispatch (#477
/// CK-2: from the occurrence it answered, when it left that one owed), at or before `time` and
/// within 48 h before it, at most 32, newest first. With O′ the next
/// occurrence after O over every counted clock, O expired when its clock has `missed`, its
/// grace ran out at or before `time`, and O′ is absent or not before that; O was superseded
/// when O′ is at or before `time` and O did not expire. Occurrences of several clocks at one
/// instant are one occurrence, which has the largest grace of its clocks, and none when one of
/// them has no `missed`. Arithmetic only: whether the pair is live, in flight or already
/// recorded is the caller's.
pub fn clock_slot_lapses(
    task: &TaskSpec,
    state: Option<&TaskRuntimeSnapshot>,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Vec<ClockSlotLapse>> {
    let Some(clocks) = counted_clocks(&task.trigger) else {
        return Ok(Vec::new());
    };
    let Some(last_dispatched) = state.and_then(|state| state.last_dispatched_unix_ms) else {
        return Ok(Vec::new());
    };
    // #477 CK-2 (register §1.516): a last dispatch that left its occurrence owed (`clock_owed`)
    // served none, so the occurrence it answered, the latest of the counted clocks at or before
    // it, is read too: its grace's end is recorded `clock_slot_expired` as any unserved one's.
    let mut read_after = last_dispatched;
    if state.is_some_and(|state| state.clock_owed) {
        let answered_at = EvaluationTime {
            unix_ms: last_dispatched,
            monotonic_ms: time
                .monotonic_ms
                .saturating_sub(time.unix_ms.saturating_sub(last_dispatched)),
        };
        let mut answered = None;
        for clock in &clocks {
            answered = answered.max(schedule_occurrences(clock.schedule, answered_at)?.0);
        }
        if let Some(occurrence) = answered {
            read_after = occurrence.saturating_sub(1);
        }
    }
    let earliest = time.unix_ms.saturating_sub(CLOCK_SLOT_LAPSE_LOOKBACK_MS);
    let read = |occurrence: u64| occurrence > read_after && occurrence >= earliest;
    let mut occurrences = BTreeMap::<u64, Option<u64>>::new();
    let mut next = None;
    for clock in clocks {
        next = min_wake(next, schedule_occurrences(clock.schedule, time)?.1);
        let grace = clock
            .missed
            .map(|MissedSlotRule::SkipAfter { grace_ms }| grace_ms);
        for occurrence in past_occurrences(clock.schedule, time, &read)? {
            occurrences
                .entry(occurrence)
                .and_modify(|existing| {
                    *existing = existing.zip(grace).map(|(left, right)| left.max(right));
                })
                .or_insert(grace);
        }
    }
    let mut lapses = Vec::new();
    let mut successor = next;
    for (occurrence, grace) in occurrences.into_iter().rev().take(CLOCK_SLOT_LAPSE_LIMIT) {
        let expired = match grace {
            Some(grace_ms) => {
                let expiry = occurrence_expiry(occurrence, grace_ms)?;
                (expiry <= time.unix_ms && successor.is_none_or(|after| expiry <= after))
                    .then_some(grace_ms)
            }
            None => None,
        };
        let kind = match expired {
            Some(grace_ms) => Some(ClockSlotLapseKind::Expired { grace_ms }),
            None => successor
                .is_some_and(|after| after <= time.unix_ms)
                .then_some(ClockSlotLapseKind::Superseded),
        };
        if let Some(kind) = kind {
            lapses.push(ClockSlotLapse {
                occurrence_unix_ms: occurrence,
                next_occurrence_unix_ms: successor,
                kind,
            });
        }
        successor = Some(occurrence);
    }
    Ok(lapses)
}

/// Workflow #372 K4 ("Live"): whether the pair would have come due, read as the evaluation
/// reads its trigger. The task is placed on the instance (its scope matches), and its trigger,
/// evaluated with `facts`, `resources` and `time` as `evaluate` evaluates it, is true once
/// every counted clock (as `clock_slot_view` counts them) is counted due. A false or unknown
/// trigger, for example a follower whose head failed or a task outside its timeline window, is
/// not live; an instance missing from `facts` is not either. #455 P2: with the readings the host
/// gave the pools read from rows of a list (`readings`), as the evaluation reads them.
pub fn clock_slot_live(
    catalog: &CompiledCatalog,
    task: &TaskSpec,
    instance_id: &str,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    readings: &GivenPoolReadings,
    time: EvaluationTime,
) -> PolicyEvaluationResult<bool> {
    let placed = facts.instances.iter().any(|instance| {
        instance.instance_id == instance_id && scope_matches_instance(&task.scope, instance)
    });
    if !placed {
        return Ok(false);
    }
    // Workflow #411 P19: the task's own last result, which no reset clears, as `evaluate` reads
    // it.
    let last_result = facts
        .tasks
        .iter()
        .find(|state| state.task_id == task.id && state.instance_id == instance_id);
    let effective_facts = project_time_validity(catalog, facts, time)?;
    let given = project_given_validity(catalog, readings, &facts.instances, time)?;
    let facts = &effective_facts;
    let bundle = catalog.catalog();
    let pool_specs: BTreeMap<&str, &PoolSpec> = bundle
        .pools
        .pools
        .iter()
        .map(|pool| (pool.id.as_str(), pool))
        .collect();
    // The pool values the evaluation reads: a static pool's, or a live pool's while the
    // record it reads is current (#386 CF-5: and while its capacity gives one).
    let pool_values = evaluation_pool_values(&pool_specs, resources, facts, &given, time);
    let timeline_events: BTreeMap<&str, &TimelineEvent> = bundle
        .timeline
        .events
        .iter()
        .map(|event| (event.id.as_str(), event))
        .collect();
    // The coordinator's ruling of 12-20: a `once_per_window` reads the instance's window and the
    // pair's snapshot as the resets leave it, as `evaluate` reads them.
    let own_window = match facts
        .instances
        .iter()
        .find(|instance| instance.instance_id == instance_id)
    {
        Some(instance) if names_once_per_window(task) => {
            current_activity_window(&bundle.activity.profiles, instance, time)?
        }
        _ => None,
    };
    let own = OwnWindow {
        window: own_window.as_ref(),
        state: facts
            .tasks
            .iter()
            .find(|state| state.task_id == task.id && state.instance_id == instance_id),
    };
    let trigger = evaluate_predicate(
        &counted_clocks_due(&task.trigger),
        last_result,
        own,
        &ScopeSelector::Instance {
            instance_id: instance_id.to_owned(),
        },
        facts,
        &pool_specs,
        &pool_values,
        time,
        &timeline_events,
        &mut Vec::new(),
    )?;
    Ok(trigger.truth == PredicateTruth::True)
}

/// A clock predicate `clock_slot_view` counts: its schedule and its `missed` rule.
struct CountedClock<'a> {
    schedule: &'a ClockSchedule,
    missed: &'a Option<MissedSlotRule>,
}

/// The counted clocks of a trigger: every `clock` reached through `all` and `any`; `None` when
/// there is none, or when one of them is an interval shorter than one hour.
fn counted_clocks(trigger: &PredicateSpec) -> Option<Vec<CountedClock<'_>>> {
    let mut clocks = Vec::new();
    collect_clock_schedules(trigger, &mut clocks);
    let short_interval = clocks.iter().any(|clock| {
        matches!(clock.schedule, ClockSchedule::Interval { every_ms, .. }
            if *every_ms < CLOCK_SLOT_MIN_INTERVAL_MS)
    });
    (!clocks.is_empty() && !short_interval).then_some(clocks)
}

fn collect_clock_schedules<'a>(predicate: &'a PredicateSpec, clocks: &mut Vec<CountedClock<'a>>) {
    match predicate {
        PredicateSpec::All { predicates } | PredicateSpec::Any { predicates } => {
            for child in predicates {
                collect_clock_schedules(child, clocks);
            }
        }
        PredicateSpec::Clock { schedule, missed } => {
            clocks.push(CountedClock { schedule, missed });
        }
        PredicateSpec::Not { .. }
        | PredicateSpec::OncePerWindow {}
        | PredicateSpec::TimelineActive { .. }
        | PredicateSpec::ResourceProjection { .. }
        | PredicateSpec::Fact { .. }
        | PredicateSpec::RecordDeadline { .. }
        | PredicateSpec::FactTimeReached { .. }
        | PredicateSpec::DependencyCompleted { .. }
        | PredicateSpec::Outcome { .. } => {}
    }
}

/// `trigger` with every counted clock (through `all` and `any`, not under a `not`) replaced by
/// a predicate that is always true: an `all` without members.
fn counted_clocks_due(trigger: &PredicateSpec) -> PredicateSpec {
    match trigger {
        PredicateSpec::All { predicates } => PredicateSpec::All {
            predicates: predicates.iter().map(counted_clocks_due).collect(),
        },
        PredicateSpec::Any { predicates } => PredicateSpec::Any {
            predicates: predicates.iter().map(counted_clocks_due).collect(),
        },
        PredicateSpec::Clock { .. } => PredicateSpec::All {
            predicates: Vec::new(),
        },
        PredicateSpec::Not { .. }
        | PredicateSpec::OncePerWindow {}
        | PredicateSpec::TimelineActive { .. }
        | PredicateSpec::ResourceProjection { .. }
        | PredicateSpec::Fact { .. }
        | PredicateSpec::RecordDeadline { .. }
        | PredicateSpec::FactTimeReached { .. }
        | PredicateSpec::DependencyCompleted { .. }
        | PredicateSpec::Outcome { .. } => trigger.clone(),
    }
}

/// Workflow #361 R7: the instant an occurrence's grace runs out; the occurrence is due only
/// before it.
fn occurrence_expiry(occurrence: u64, grace_ms: u64) -> PolicyEvaluationResult<u64> {
    occurrence
        .checked_add(grace_ms)
        .ok_or_else(|| PolicyEvaluationError::overflow("clock occurrence grace overflowed"))
}

/// The occurrences of `schedule` at or before `time`, newest first, for as long as `read`
/// accepts them, and at most `CLOCK_SLOT_LAPSE_LIMIT`.
fn past_occurrences(
    schedule: &ClockSchedule,
    time: EvaluationTime,
    read: &impl Fn(u64) -> bool,
) -> PolicyEvaluationResult<Vec<u64>> {
    let source = match schedule {
        ClockSchedule::Interval { clock_source, .. }
        | ClockSchedule::At { clock_source, .. }
        | ClockSchedule::Daily { clock_source, .. }
        | ClockSchedule::Weekly { clock_source, .. }
        | ClockSchedule::Monthly { clock_source, .. } => clock_source,
    };
    let clock = ClockCoordinate::new(source, time)?;
    let mut found = Vec::new();
    let mut cursor = clock.now_ms;
    while found.len() < CLOCK_SLOT_LAPSE_LIMIT {
        let at = ClockCoordinate {
            now_ms: cursor,
            unix_delta_ms: clock.unix_delta_ms,
            utc_offset_minutes: clock.utc_offset_minutes,
        };
        let Some(occurrence) = schedule_occurrences_on_clock(schedule, &at)?
            .0
            .filter(|occurrence| read(*occurrence))
        else {
            break;
        };
        found.push(occurrence);
        // The next cursor is the coordinate one millisecond before this occurrence.
        let Some(before) = u64::try_from(i128::from(occurrence) - clock.unix_delta_ms)
            .ok()
            .and_then(|coordinate| coordinate.checked_sub(1))
        else {
            break;
        };
        cursor = before;
    }
    Ok(found)
}

fn schedule_occurrences(
    schedule: &ClockSchedule,
    time: EvaluationTime,
) -> PolicyEvaluationResult<(Option<u64>, Option<u64>)> {
    let source = match schedule {
        ClockSchedule::Interval { clock_source, .. }
        | ClockSchedule::At { clock_source, .. }
        | ClockSchedule::Daily { clock_source, .. }
        | ClockSchedule::Weekly { clock_source, .. }
        | ClockSchedule::Monthly { clock_source, .. } => clock_source,
    };
    let clock = ClockCoordinate::new(source, time)?;
    schedule_occurrences_on_clock(schedule, &clock)
}

fn schedule_occurrences_on_clock(
    schedule: &ClockSchedule,
    clock: &ClockCoordinate,
) -> PolicyEvaluationResult<(Option<u64>, Option<u64>)> {
    let occurrences = match schedule {
        ClockSchedule::Interval {
            every_ms,
            anchor_ms,
            ..
        } => {
            if clock.now_ms < *anchor_ms {
                (None, Some(*anchor_ms))
            } else {
                let elapsed = clock.now_ms - *anchor_ms;
                let latest = anchor_ms.saturating_add((elapsed / every_ms) * every_ms);
                (Some(latest), latest.checked_add(*every_ms))
            }
        }
        ClockSchedule::At { at_ms, .. } => {
            if clock.now_ms < *at_ms {
                (None, Some(*at_ms))
            } else {
                (Some(*at_ms), None)
            }
        }
        ClockSchedule::Daily { minutes_of_day, .. } => {
            daily_occurrences(clock.utc_offset_minutes, minutes_of_day, clock.now_ms)
        }
        ClockSchedule::Weekly {
            weekday,
            minute_of_day,
            ..
        } => weekly_occurrences(
            clock.utc_offset_minutes,
            *weekday,
            *minute_of_day,
            clock.now_ms,
        ),
        ClockSchedule::Monthly {
            day_of_month,
            minute_of_day,
            ..
        } => monthly_occurrences(
            clock.utc_offset_minutes,
            *day_of_month,
            *minute_of_day,
            clock.now_ms,
        ),
    };
    Ok((
        occurrences
            .0
            .map(|value| clock.to_unix_ms(value))
            .transpose()?,
        occurrences
            .1
            .map(|value| clock.to_unix_ms(value))
            .transpose()?,
    ))
}

/// Invalidation is an occurrence, independent of availability duration. The last
/// occurrence inside validity remains effective after the interval has closed.
fn invalidation_occurrences(
    event: &TimelineEvent,
    time: EvaluationTime,
) -> PolicyEvaluationResult<(Option<u64>, Option<u64>)> {
    let Some(validity) = &event.validity else {
        return schedule_occurrences(&event.schedule, time);
    };
    let source = match &event.schedule {
        ClockSchedule::Interval { clock_source, .. }
        | ClockSchedule::At { clock_source, .. }
        | ClockSchedule::Daily { clock_source, .. }
        | ClockSchedule::Weekly { clock_source, .. }
        | ClockSchedule::Monthly { clock_source, .. } => clock_source,
    };
    let clock = ClockCoordinate::new(source, time)?;
    let at = |unix_ms: u64| -> PolicyEvaluationResult<(Option<u64>, Option<u64>)> {
        let coordinate = i128::from(unix_ms) - clock.unix_delta_ms;
        if coordinate < 0 {
            return Ok((None, None));
        }
        let cursor = ClockCoordinate {
            now_ms: u64::try_from(coordinate)
                .map_err(|_| PolicyEvaluationError::overflow("reset coordinate overflowed"))?,
            unix_delta_ms: clock.unix_delta_ms,
            utc_offset_minutes: clock.utc_offset_minutes,
        };
        schedule_occurrences_on_clock(&event.schedule, &cursor)
    };
    let until = validity.until_unix_ms.0;
    let latest = if time.unix_ms < validity.from_unix_ms {
        None
    } else {
        at(until.map_or(time.unix_ms, |end| time.unix_ms.min(end - 1)))?
            .0
            .filter(|occurrence| *occurrence >= validity.from_unix_ms)
    };
    let next = if until.is_some_and(|end| time.unix_ms >= end) {
        None
    } else if time.unix_ms < validity.from_unix_ms {
        let (latest, next) = at(validity.from_unix_ms)?;
        latest
            .filter(|occurrence| *occurrence == validity.from_unix_ms)
            .or(next)
    } else {
        at(time.unix_ms)?.1
    };
    Ok((
        latest,
        next.filter(|occurrence| until.is_none_or(|end| *occurrence < end)),
    ))
}

fn next_schedule_occurrence(
    schedule: &ClockSchedule,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Option<u64>> {
    Ok(schedule_occurrences(schedule, time)?.1)
}

struct ClockCoordinate {
    now_ms: u64,
    unix_delta_ms: i128,
    utc_offset_minutes: i16,
}

impl ClockCoordinate {
    fn new(source: &ClockSource, time: EvaluationTime) -> PolicyEvaluationResult<Self> {
        match source {
            ClockSource::Local => Ok(Self {
                now_ms: time.monotonic_ms,
                unix_delta_ms: i128::from(time.unix_ms) - i128::from(time.monotonic_ms),
                utc_offset_minutes: 0,
            }),
            ClockSource::Server {
                utc_offset_minutes,
                dst_offset_minutes,
                maintenance_drift_ms,
                ..
            }
            | ClockSource::Reveal {
                utc_offset_minutes,
                dst_offset_minutes,
                maintenance_drift_ms,
                ..
            } => {
                let nominal_now = i128::from(time.unix_ms) - i128::from(*maintenance_drift_ms);
                let now_ms = u64::try_from(nominal_now).map_err(|_| {
                    PolicyEvaluationError::overflow(
                        "clock maintenance drift moved the evaluation before the Unix epoch",
                    )
                })?;
                let effective_offset = i32::from(*utc_offset_minutes)
                    .checked_add(i32::from(*dst_offset_minutes))
                    .and_then(|value| i16::try_from(value).ok())
                    .ok_or_else(|| {
                        PolicyEvaluationError::overflow("clock UTC/DST offset overflowed")
                    })?;
                Ok(Self {
                    now_ms,
                    unix_delta_ms: i128::from(*maintenance_drift_ms),
                    utc_offset_minutes: effective_offset,
                })
            }
        }
    }

    fn to_unix_ms(&self, coordinate_ms: u64) -> PolicyEvaluationResult<u64> {
        u64::try_from(i128::from(coordinate_ms) + self.unix_delta_ms).map_err(|_| {
            PolicyEvaluationError::overflow("clock occurrence cannot be represented as Unix time")
        })
    }
}

fn daily_occurrences(offset_minutes: i16, minutes: &[u16], now: u64) -> (Option<u64>, Option<u64>) {
    const DAY_MS: i128 = 86_400_000;
    let offset_ms = i128::from(offset_minutes) * 60_000;
    let local_now = i128::from(now) + offset_ms;
    let day = local_now.div_euclid(DAY_MS);
    let within_day = local_now.rem_euclid(DAY_MS);
    let current_minute = within_day / 60_000;

    let latest_minute = minutes
        .iter()
        .copied()
        .map(i128::from)
        .filter(|minute| *minute <= current_minute)
        .max();
    let latest_local = latest_minute
        .map(|minute| day * DAY_MS + minute * 60_000)
        .or_else(|| {
            minutes
                .iter()
                .copied()
                .map(i128::from)
                .max()
                .map(|minute| (day - 1) * DAY_MS + minute * 60_000)
        });
    let next_local = minutes
        .iter()
        .copied()
        .map(i128::from)
        .filter(|minute| *minute > current_minute)
        .min()
        .map(|minute| day * DAY_MS + minute * 60_000)
        .or_else(|| {
            minutes
                .iter()
                .copied()
                .map(i128::from)
                .min()
                .map(|minute| (day + 1) * DAY_MS + minute * 60_000)
        });
    (
        latest_local.and_then(|value| local_to_unix(value, offset_ms)),
        next_local.and_then(|value| local_to_unix(value, offset_ms)),
    )
}

fn weekly_occurrences(
    offset_minutes: i16,
    weekday: u8,
    minute_of_day: u16,
    now: u64,
) -> (Option<u64>, Option<u64>) {
    const DAY_MS: i128 = 86_400_000;
    let offset_ms = i128::from(offset_minutes) * 60_000;
    let local_now = i128::from(now) + offset_ms;
    let day = local_now.div_euclid(DAY_MS);
    let current_minute = local_now.rem_euclid(DAY_MS) / 60_000;
    let current_weekday = (day + 3).rem_euclid(7) + 1;
    let target_weekday = i128::from(weekday);
    let target_minute = i128::from(minute_of_day);

    let mut days_since = (current_weekday - target_weekday).rem_euclid(7);
    if days_since == 0 && current_minute < target_minute {
        days_since = 7;
    }
    let latest_local = (day - days_since) * DAY_MS + target_minute * 60_000;

    let mut days_ahead = (target_weekday - current_weekday).rem_euclid(7);
    if days_ahead == 0 && target_minute <= current_minute {
        days_ahead = 7;
    }
    let next_local = (day + days_ahead) * DAY_MS + target_minute * 60_000;
    (
        local_to_unix(latest_local, offset_ms),
        local_to_unix(next_local, offset_ms),
    )
}

/// #477 CK-1 (register §1.510): the latest occurrence at or before `now` and the next one after it
/// of minute `minute_of_day` of day `day_of_month` (1 to 28) of every month, on the local time
/// `offset_minutes` ahead of the coordinate, as [`weekly_occurrences`] reaches its local time.
fn monthly_occurrences(
    offset_minutes: i16,
    day_of_month: u8,
    minute_of_day: u16,
    now: u64,
) -> (Option<u64>, Option<u64>) {
    const DAY_MS: i128 = 86_400_000;
    let offset_ms = i128::from(offset_minutes) * 60_000;
    let local_now = i128::from(now) + offset_ms;
    let month = month_of_day(local_now.div_euclid(DAY_MS));
    let at_month = |index: i128| {
        day_of_month_in(index, i128::from(day_of_month)) * DAY_MS
            + i128::from(minute_of_day) * 60_000
    };
    let this_month = at_month(month);
    let (latest_local, next_local) = if this_month <= local_now {
        (this_month, at_month(month + 1))
    } else {
        (at_month(month - 1), this_month)
    };
    (
        local_to_unix(latest_local, offset_ms),
        local_to_unix(next_local, offset_ms),
    )
}

/// #477 CK-1: the month of the Gregorian calendar the day `day` (days since 1970-01-01) lies in,
/// counted as `year * 12 + month - 1` (month 1 to 12): a year counted from 1 March, so February
/// is its last month, in eras of 400 years (146 097 days).
fn month_of_day(day: i128) -> i128 {
    let shifted = day + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    (era * 400 + year_of_era) * 12 + month_from_march + 2
}

/// #477 CK-1: the day (days since 1970-01-01) of day `day` (1 to 28) of the month `month`, counted
/// as [`month_of_day`] counts it, whose inverse it is.
fn day_of_month_in(month: i128, day: i128) -> i128 {
    let month_from_march = (month + 10).rem_euclid(12);
    let year = (month - month_from_march - 2).div_euclid(12);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

fn local_to_unix(local_ms: i128, offset_ms: i128) -> Option<u64> {
    u64::try_from(local_ms - offset_ms).ok()
}

fn min_wake(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    }
}

fn consider_preload_hint(current: &mut Option<PreloadHint>, candidate: PreloadHint) {
    let replace = current.as_ref().is_none_or(|existing| {
        candidate.not_before_unix_ms < existing.not_before_unix_ms
            || (candidate.not_before_unix_ms == existing.not_before_unix_ms
                && candidate.task_id < existing.task_id)
    });
    if replace {
        *current = Some(candidate);
    }
}

fn deterministic_tie_breaker(seed: u64, task_id: &str, instance_id: &str) -> u64 {
    let mut hasher = Sha256::new();
    hasher.update(seed.to_be_bytes());
    hash_part(&mut hasher, task_id.as_bytes());
    hash_part(&mut hasher, instance_id.as_bytes());
    let digest = hasher.finalize();
    u64::from_be_bytes(digest[..8].try_into().expect("sha256 prefix"))
}

fn deterministic_decision_id(
    catalog_hash: &str,
    task_id: &str,
    instance_id: &str,
    ledger_position: u64,
    fact_snapshot_id: &str,
    unix_ms: u64,
    seed: u64,
) -> String {
    let mut hasher = Sha256::new();
    hash_part(&mut hasher, catalog_hash.as_bytes());
    hash_part(&mut hasher, task_id.as_bytes());
    hash_part(&mut hasher, instance_id.as_bytes());
    hasher.update(ledger_position.to_be_bytes());
    hash_part(&mut hasher, fact_snapshot_id.as_bytes());
    hasher.update(unix_ms.to_be_bytes());
    hasher.update(seed.to_be_bytes());
    format!("decision:{:x}", hasher.finalize())
}

/// Workflow #455 G-R2s fix round 3 (register §1.369): the part [`targets_void_decision_id`]
/// hashes before the identity it extends.
const TARGETS_VOID_IDENTITY_PART: &[u8] = b"targets-void";

/// Workflow #455 G-R2s fix round 3 (register §1.369; `contracts/resource-targets.md`, "A game whose
/// root cannot be composed"): the decision identity of a candidate of an instance that
/// holds a target record, the record left out whole because its game's root cannot be composed
/// ([`LeftOutFacts::targets_void`]): its [`deterministic_decision_id`] `decision_id`
/// hashed once more after [`TARGETS_VOID_IDENTITY_PART`]. The void changes the decision, and a
/// root that heals appends nothing to the ledger, so without it two evaluations of one instant,
/// ledger position and snapshot, one before and one after the heal, would give two decisions one
/// identity (`policy_decision_identity_conflict`). Every other candidate's identity is
/// [`deterministic_decision_id`]'s, unchanged; fix round 4: a voided instance's without a record
/// too, whose decision the void does not change.
fn targets_void_decision_id(decision_id: &str) -> String {
    let mut hasher = Sha256::new();
    hash_part(&mut hasher, TARGETS_VOID_IDENTITY_PART);
    hash_part(&mut hasher, decision_id.as_bytes());
    format!("decision:{:x}", hasher.finalize())
}

/// Workflow #455 RR3 (register §1.538): the part [`record_needs_decision_id`] hashes before the
/// identity it extends.
const RECORD_NEEDS_IDENTITY_PART: &[u8] = b"goal-records-needs";

/// Workflow #455 RR3 (register §1.538, ruling 6; `contracts/resource-targets.md`, "Needs computed
/// from the records"): the decision identity of a candidate of an instance that holds stored
/// records: its identity so far hashed once more after [`RECORD_NEEDS_IDENTITY_PART`] with the
/// identity of the needs computed for the instance (`needs_identity`). A change of a progress
/// list, of the records or of the tables changes the needs, and a change of the tables appends
/// nothing to the ledger; without it two evaluations of one instant, ledger position and snapshot
/// on two tables would give two decisions one identity. Every candidate of an instance without
/// stored records keeps the identity it had.
fn record_needs_decision_id(decision_id: &str, needs_identity: &str) -> String {
    let mut hasher = Sha256::new();
    hash_part(&mut hasher, RECORD_NEEDS_IDENTITY_PART);
    hash_part(&mut hasher, decision_id.as_bytes());
    hash_part(&mut hasher, needs_identity.as_bytes());
    format!("decision:{:x}", hasher.finalize())
}

fn hash_part(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

/// A reason whose code carries no values.
fn reason(code: impl Into<Code>, detail: impl Into<String>) -> DecisionReason {
    reason_with(Outcome::new(code), detail)
}

/// A reason with its outcome built, values included.
fn reason_with(outcome: Outcome, detail: impl Into<String>) -> DecisionReason {
    DecisionReason {
        outcome,
        detail: detail.into(),
    }
}

/// Workflow #455 G-R2s round 2 (register §1.369; `contracts/resource-targets.md`, "A game whose
/// root cannot be composed"): the reason of a candidate of an instance whose game's root the
/// Runtime cannot compose ([`LeftOutFacts::targets_void`]), on an instance that holds a target
/// record: the record is left out for it until a composition of its game succeeds. It stands
/// where the record's policy-level reason would, after the reasons of the instance's resolution
/// without the record and before the base term's `resource_weights`.
fn uncomposed_left_out_reason() -> DecisionReason {
    reason(
        PolicyCode::ResourceTargetRootUncomposed,
        "the packs of the instance's game could not be read or composed as a whole; the \
         instance's resource targets are left out and the candidate is weighed as on an instance \
         without a record until a composition of its game succeeds",
    )
}

/// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One pick per device per round"): the
/// reason of a candidate of `instance_id` whose device `winner`'s candidate of `winner_task` won
/// this round: `device_group_waiting`, `selected`.
fn device_group_selected_reason(
    instance_id: &str,
    winner: &str,
    winner_task: &str,
) -> DecisionReason {
    reason_with(
        Outcome::new(PolicyCode::DeviceGroupWaiting)
            .instance_id(instance_id)
            .alias(winner)
            .device_group_wait(crate::codes::DeviceGroupWait::Selected)
            .task_id(winner_task),
        format!(
            "device_group_wait=selected alias={winner} task_id={winner_task}: another member of \
             the device won it for the evaluation round"
        ),
    )
}

/// #486 ASLEEP-1 (register §1.497): the reason of the candidate the round would have selected on
/// the asleep instance `instance_id`: `instance_asleep_wake_due`.
fn asleep_reason(instance_id: &str) -> DecisionReason {
    reason_with(
        Outcome::new(PolicyCode::InstanceAsleepWakeDue).instance_id(instance_id),
        format!(
            "instance_id={instance_id}: the instance is asleep, and this task is what it is woken \
             for"
        ),
    )
}

/// #503 WAKE (register §1.549; `contracts/scheduling/README.md`, "Below a pool's trigger line"):
/// the reason of a consumer the asleep instance `instance_id` holds below a regenerating pool's
/// trigger line until `release`: `instance_asleep_below_trigger_line`, with the pool whose line
/// comes first (`trigger`), its reading and its trigger line as read now, and where its lines come
/// from.
fn asleep_below_trigger_reason(
    instance_id: &str,
    trigger: &capped::TriggerAt,
    release: u64,
) -> DecisionReason {
    let said = reason_with(
        Outcome::new(PolicyCode::InstanceAsleepBelowTriggerLine)
            .instance_id(instance_id)
            .pool_id(trigger.pool_id.as_str())
            .pool_reading(trigger.reading)
            .trigger_line(trigger.trigger)
            .next_eligible_unix_ms(release)
            .lines_source(trigger.source),
        format!(
            "instance_id={instance_id} pool_id={} pool_reading={} trigger_line={} \
             next_eligible_unix_ms={release} lines_source={}: the instance is asleep and the pool \
             reads below its trigger line, so this task is no reason to wake it before then",
            trigger.pool_id,
            trigger.reading,
            trigger.trigger,
            trigger.source.as_str()
        ),
    );
    with_amount_source(said, trigger.booked)
}

fn normalize_suggestions(suggestions: &mut Vec<DetectionSuggestion>) {
    suggestions.sort_by(|left, right| {
        scope_key(&left.scope)
            .cmp(&scope_key(&right.scope))
            .then_with(|| left.fact_key.cmp(&right.fact_key))
            .then_with(|| left.reason.cmp(&right.reason))
    });
    suggestions.dedup();
}

fn scope_key(scope: &ScopeSelector) -> String {
    match scope {
        ScopeSelector::Instance { instance_id } => format!("instance:{instance_id}"),
        ScopeSelector::Server { server_id } => format!("server:{server_id}"),
        ScopeSelector::Game { game_id } => format!("game:{game_id}"),
    }
}

fn validate_inputs(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    time: EvaluationTime,
) -> PolicyEvaluationResult<()> {
    validate_count("facts", facts.facts.len(), MAX_EVALUATION_FACTS)?;
    validate_count("outcomes", facts.outcomes.len(), MAX_EVALUATION_OUTCOMES)?;
    validate_count("task states", facts.tasks.len(), MAX_EVALUATION_TASK_STATES)?;
    validate_count("instances", facts.instances.len(), MAX_EVALUATION_INSTANCES)?;
    validate_count("pools", resources.pools.len(), MAX_EVALUATION_POOLS)?;
    validate_count("hosts", resources.hosts.len(), MAX_EVALUATION_HOSTS)?;
    validate_count(
        "priority offsets",
        facts.priority_offsets.len(),
        MAX_EVALUATION_PRIORITY_OFFSETS,
    )?;
    validate_id("fact snapshot id", &facts.fact_snapshot_id)?;

    let mut offset_keys = BTreeSet::new();
    for offset in &facts.priority_offsets {
        validate_id("priority offset task id", &offset.task_id)?;
        if let Some(instance_id) = &offset.instance_id {
            validate_instance_alias(instance_id)?;
        }
        validate_observation_time(
            "priority offset",
            offset.observed_at_unix_ms,
            time.unix_ms,
            PolicyInputRejection::new(
                PolicyInput::PriorityOffset,
                PolicyInputProblem::ObservedAfterEvaluation,
            )
            .task(&offset.task_id)
            .instance(offset.instance_id.as_deref()),
        )?;
        if offset.offset_milli < -MAX_PRIORITY_OFFSET_MILLI
            || offset.offset_milli > MAX_PRIORITY_OFFSET_MILLI
        {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "priority offset for task '{}' exceeds {MAX_PRIORITY_OFFSET_MILLI} milli",
                    offset.task_id
                ),
                PolicyInputRejection::new(
                    PolicyInput::PriorityOffset,
                    PolicyInputProblem::ValueInvalid,
                )
                .task(&offset.task_id)
                .instance(offset.instance_id.as_deref()),
            ));
        }
        if !offset_keys.insert((offset.task_id.as_str(), offset.instance_id.as_deref())) {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "duplicate priority offset '{}:{}'",
                    offset.task_id,
                    offset.instance_id.as_deref().unwrap_or("*")
                ),
                PolicyInputRejection::new(
                    PolicyInput::PriorityOffset,
                    PolicyInputProblem::Duplicate,
                )
                .task(&offset.task_id)
                .instance(offset.instance_id.as_deref()),
            ));
        }
    }

    let task_ids: BTreeSet<&str> = catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .map(|task| task.id.as_str())
        .collect();

    let mut host_ids = BTreeSet::new();
    for host in &resources.hosts {
        validate_id("host id", &host.host_id)?;
        if !host_ids.insert(host.host_id.as_str()) {
            return Err(PolicyEvaluationError::invalid(format!(
                "duplicate host '{}'",
                host.host_id
            )));
        }
        if [
            host.cpu_available_milli,
            host.gpu_available_milli,
            host.io_available_milli,
        ]
        .into_iter()
        .any(|value| value > 1_000)
            || host.host_responsiveness_basis_points > 10_000
            || host.third_party_pressure_basis_points > 10_000
            || host.heavy_dispatch_limit == 0
            || host.active_heavy_dispatches > host.heavy_dispatch_limit
            || host.heavy_threshold_milli == 0
        {
            return Err(PolicyEvaluationError::invalid(format!(
                "host '{}' resource and contention limits are invalid",
                host.host_id
            )));
        }
    }

    let mut instance_ids = BTreeSet::new();
    for instance in &facts.instances {
        validate_instance_alias(&instance.instance_id)?;
        validate_id("instance server id", &instance.server_id)?;
        validate_id("instance game id", &instance.game_id)?;
        validate_id("instance host id", &instance.host_id)?;
        if !instance_ids.insert(instance.instance_id.as_str()) {
            return Err(PolicyEvaluationError::invalid(format!(
                "duplicate instance '{}'",
                instance.instance_id
            )));
        }
        if !host_ids.contains(instance.host_id.as_str()) {
            return Err(PolicyEvaluationError::invalid(format!(
                "instance '{}' references missing host '{}'",
                instance.instance_id, instance.host_id
            )));
        }
        validate_unique_ids("instance capability", &instance.capability_operation_ids)?;
        validate_unique_ids("instance affinity", &instance.preferred_task_ids)?;
        for task_id in &instance.preferred_task_ids {
            if !task_ids.contains(task_id.as_str()) {
                return Err(PolicyEvaluationError::invalid(format!(
                    "instance '{}' prefers unknown task '{}'",
                    instance.instance_id, task_id
                )));
            }
        }
    }

    let mut fact_keys = BTreeSet::new();
    for fact in &facts.facts {
        validate_id("fact key", &fact.fact_key)?;
        validate_input_scope("fact", &fact.scope, &instance_ids)?;
        validate_observation_time(
            "fact",
            fact.observed_at_unix_ms,
            time.unix_ms,
            PolicyInputRejection::new(
                PolicyInput::Fact,
                PolicyInputProblem::ObservedAfterEvaluation,
            )
            .fact_key(&fact.fact_key)
            .scope(&fact.scope),
        )?;
        if fact.confidence_milli > 1_000
            || fact
                .expires_at_unix_ms
                .is_some_and(|expires| expires <= fact.observed_at_unix_ms)
            || !observed_fact_value_is_bounded(&fact.value)
        {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "fact '{}:{}' metadata or value is invalid",
                    scope_key(&fact.scope),
                    fact.fact_key
                ),
                PolicyInputRejection::new(PolicyInput::Fact, PolicyInputProblem::ValueInvalid)
                    .fact_key(&fact.fact_key)
                    .scope(&fact.scope),
            ));
        }
        if !fact_keys.insert((scope_key(&fact.scope), fact.fact_key.as_str())) {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "duplicate fact '{}:{}'",
                    scope_key(&fact.scope),
                    fact.fact_key
                ),
                PolicyInputRejection::new(PolicyInput::Fact, PolicyInputProblem::Duplicate)
                    .fact_key(&fact.fact_key)
                    .scope(&fact.scope),
            ));
        }
    }

    let mut outcome_keys = BTreeSet::new();
    for outcome in &facts.outcomes {
        validate_id("outcome task id", &outcome.task_id)?;
        validate_instance_alias(&outcome.instance_id)?;
        validate_id("outcome key", &outcome.outcome_key)?;
        if !task_ids.contains(outcome.task_id.as_str()) {
            return Err(PolicyEvaluationError::invalid_input(
                format!("outcome references unknown task '{}'", outcome.task_id),
                PolicyInputRejection::new(
                    PolicyInput::Outcome,
                    PolicyInputProblem::UnknownReference,
                )
                .task(&outcome.task_id)
                .instance(Some(&outcome.instance_id)),
            ));
        }
        if !instance_ids.contains(outcome.instance_id.as_str()) {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "outcome references unknown instance '{}'",
                    outcome.instance_id
                ),
                PolicyInputRejection::new(
                    PolicyInput::Outcome,
                    PolicyInputProblem::UnknownReference,
                )
                .task(&outcome.task_id)
                .instance(Some(&outcome.instance_id)),
            ));
        }
        validate_observation_time(
            "outcome",
            outcome.observed_at_unix_ms,
            time.unix_ms,
            PolicyInputRejection::new(
                PolicyInput::Outcome,
                PolicyInputProblem::ObservedAfterEvaluation,
            )
            .task(&outcome.task_id)
            .instance(Some(&outcome.instance_id)),
        )?;
        if outcome
            .expires_at_unix_ms
            .is_some_and(|expiry| expiry <= outcome.observed_at_unix_ms)
        {
            return Err(PolicyEvaluationError::invalid_input(
                "outcome expiration must follow observation",
                PolicyInputRejection::new(PolicyInput::Outcome, PolicyInputProblem::ValueInvalid)
                    .task(&outcome.task_id)
                    .instance(Some(&outcome.instance_id)),
            ));
        }
        if let Some(window_id) = &outcome.activity_window_id {
            validate_id("outcome activity window id", window_id)?;
        }
        if !outcome_keys.insert((
            outcome.task_id.as_str(),
            outcome.instance_id.as_str(),
            outcome.outcome_key.as_str(),
        )) {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "duplicate outcome '{}:{}:{}'",
                    outcome.task_id, outcome.instance_id, outcome.outcome_key
                ),
                PolicyInputRejection::new(PolicyInput::Outcome, PolicyInputProblem::Duplicate)
                    .task(&outcome.task_id)
                    .instance(Some(&outcome.instance_id)),
            ));
        }
    }

    let mut state_ids = BTreeSet::new();
    for state in &facts.tasks {
        validate_id("task state id", &state.task_id)?;
        validate_instance_alias(&state.instance_id)?;
        // Workflow #384 D2-S4: a recognition maintenance package's dispatches keep their clocks
        // under the reserved fact refresh task.
        if state.task_id != FACT_REFRESH_TASK_ID && !task_ids.contains(state.task_id.as_str()) {
            return Err(PolicyEvaluationError::invalid_input(
                format!("task state references unknown task '{}'", state.task_id),
                PolicyInputRejection::new(
                    PolicyInput::TaskState,
                    PolicyInputProblem::UnknownReference,
                )
                .task(&state.task_id)
                .instance(Some(&state.instance_id)),
            ));
        }
        if !instance_ids.contains(state.instance_id.as_str()) {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "task state references unknown instance '{}'",
                    state.instance_id
                ),
                PolicyInputRejection::new(
                    PolicyInput::TaskState,
                    PolicyInputProblem::UnknownReference,
                )
                .task(&state.task_id)
                .instance(Some(&state.instance_id)),
            ));
        }
        if !state_ids.insert((state.task_id.as_str(), state.instance_id.as_str())) {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "duplicate task state '{}:{}'",
                    state.task_id, state.instance_id
                ),
                PolicyInputRejection::new(PolicyInput::TaskState, PolicyInputProblem::Duplicate)
                    .task(&state.task_id)
                    .instance(Some(&state.instance_id)),
            ));
        }
        for timestamp in [state.last_dispatched_unix_ms, state.eligible_since_unix_ms]
            .into_iter()
            .flatten()
        {
            validate_observation_time(
                "task state",
                timestamp,
                time.unix_ms,
                PolicyInputRejection::new(
                    PolicyInput::TaskState,
                    PolicyInputProblem::ObservedAfterEvaluation,
                )
                .task(&state.task_id)
                .instance(Some(&state.instance_id)),
            )?;
        }
        if state
            .last_duration_ms
            .is_some_and(|duration| duration > MAX_TASK_LAST_DURATION_MS)
            || state
                .failure_streak
                .is_some_and(|streak| streak > MAX_TASK_FAILURE_STREAK)
        {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "task state '{}:{}' last duration exceeds {MAX_TASK_LAST_DURATION_MS} ms or failure streak exceeds {MAX_TASK_FAILURE_STREAK}",
                    state.task_id, state.instance_id
                ),
                PolicyInputRejection::new(PolicyInput::TaskState, PolicyInputProblem::ValueInvalid)
                    .task(&state.task_id)
                    .instance(Some(&state.instance_id)),
            ));
        }
        if let Some(completed) = &state.completed_window {
            validate_id("completed activity window id", &completed.window_id)?;
            validate_observation_time(
                "completed activity window",
                completed.completed_at_unix_ms,
                time.unix_ms,
                PolicyInputRejection::new(
                    PolicyInput::CompletedWindow,
                    PolicyInputProblem::ObservedAfterEvaluation,
                )
                .task(&state.task_id)
                .instance(Some(&state.instance_id)),
            )?;
            if state.terminal_state.is_none() {
                return Err(PolicyEvaluationError::invalid_input(
                    "completed activity window requires a settled terminal state",
                    PolicyInputRejection::new(
                        PolicyInput::CompletedWindow,
                        PolicyInputProblem::ValueInvalid,
                    )
                    .task(&state.task_id)
                    .instance(Some(&state.instance_id)),
                ));
            }
        }
    }

    let pool_specs: BTreeMap<&str, &PoolSpec> = catalog
        .catalog()
        .pools
        .pools
        .iter()
        .map(|pool| (pool.id.as_str(), pool))
        .collect();
    let mut observed_pool_ids = BTreeSet::new();
    for pool in &resources.pools {
        validate_id("pool id", &pool.pool_id)?;
        validate_observation_time(
            "pool",
            pool.observed_at_unix_ms,
            time.unix_ms,
            PolicyInputRejection::new(
                PolicyInput::Pool,
                PolicyInputProblem::ObservedAfterEvaluation,
            )
            .pool(&pool.pool_id),
        )?;
        let Some(spec) = pool_specs.get(pool.pool_id.as_str()) else {
            return Err(PolicyEvaluationError::invalid_input(
                format!("pool snapshot references unknown pool '{}'", pool.pool_id),
                PolicyInputRejection::new(PolicyInput::Pool, PolicyInputProblem::UnknownReference)
                    .pool(&pool.pool_id),
            ));
        };
        // #386 CF-5: a value may exceed a capacity read from its fact.
        if let Some(capacity) = spec.capacity.constant()
            && pool.value > capacity
        {
            return Err(PolicyEvaluationError::invalid_input(
                format!(
                    "pool '{}' value {} exceeds capacity {capacity}",
                    pool.pool_id, pool.value
                ),
                PolicyInputRejection::new(PolicyInput::Pool, PolicyInputProblem::ValueInvalid)
                    .pool(&pool.pool_id),
            ));
        }
        if !observed_pool_ids.insert(pool.pool_id.as_str()) {
            return Err(PolicyEvaluationError::invalid_input(
                format!("duplicate pool snapshot '{}'", pool.pool_id),
                PolicyInputRejection::new(PolicyInput::Pool, PolicyInputProblem::Duplicate)
                    .pool(&pool.pool_id),
            ));
        }
    }
    Ok(())
}

fn observed_fact_value_is_bounded(value: &FactValue) -> bool {
    match value {
        FactValue::String(value) => value.len() <= MAX_TEXT_BYTES,
        FactValue::RecordList(records) => {
            records.len() <= MAX_OBSERVED_RECORD_LIST_ROWS
                && records.iter().all(|record| {
                    record.len() <= 64
                        && record.iter().all(|(key, value)| {
                            !key.is_empty()
                                && key.len() <= MAX_TEXT_BYTES
                                && !key.chars().any(char::is_control)
                                && !matches!(
                                    value,
                                    crate::FactScalar::String(text)
                                        if text.len() > MAX_TEXT_BYTES
                                            || text.chars().any(char::is_control)
                                )
                        })
                })
        }
        FactValue::Boolean(_)
        | FactValue::Integer(_)
        | FactValue::TimestampMs(_)
        | FactValue::DurationMs(_) => true,
    }
}

fn validate_input_scope(
    label: &str,
    scope: &ScopeSelector,
    instance_ids: &BTreeSet<&str>,
) -> PolicyEvaluationResult<()> {
    match scope {
        ScopeSelector::Instance { instance_id } => {
            validate_instance_alias(instance_id)?;
            if !instance_ids.contains(instance_id.as_str()) {
                return Err(PolicyEvaluationError::invalid(format!(
                    "{label} scope references unknown instance '{instance_id}'"
                )));
            }
        }
        ScopeSelector::Server { server_id } => {
            validate_id(&format!("{label} server id"), server_id)?;
        }
        ScopeSelector::Game { game_id } => {
            validate_id(&format!("{label} game id"), game_id)?;
        }
    }
    Ok(())
}

fn validate_count(label: &str, count: usize, maximum: usize) -> PolicyEvaluationResult<()> {
    if count > maximum {
        return Err(PolicyEvaluationError::invalid(format!(
            "{label} count {count} exceeds {maximum}"
        )));
    }
    Ok(())
}

/// An input observed later than the evaluation's time is refused. ISO-PE (#419): the refusal
/// names the input (`rejection`), its observation time and the evaluation's time.
fn validate_observation_time(
    label: &str,
    observed: u64,
    now: u64,
    rejection: PolicyInputRejection,
) -> PolicyEvaluationResult<()> {
    if observed > now {
        return Err(PolicyEvaluationError::invalid_input(
            format!("{label} timestamp {observed} is later than evaluation time {now}"),
            PolicyInputRejection {
                observed_at_unix_ms: Some(observed),
                evaluated_at_unix_ms: Some(now),
                ..rejection
            },
        ));
    }
    Ok(())
}

fn validate_unique_ids(label: &str, values: &[String]) -> PolicyEvaluationResult<()> {
    let mut unique = BTreeSet::new();
    for value in values {
        validate_id(label, value)?;
        if !unique.insert(value.as_str()) {
            return Err(PolicyEvaluationError::invalid(format!(
                "duplicate {label} '{value}'"
            )));
        }
    }
    Ok(())
}

fn validate_id(label: &str, value: &str) -> PolicyEvaluationResult<()> {
    if value.trim().is_empty() || value.len() > crate::MAX_ID_BYTES {
        return Err(PolicyEvaluationError::invalid(format!(
            "{label} must contain 1 to {} bytes",
            crate::MAX_ID_BYTES
        )));
    }
    Ok(())
}

fn validate_instance_alias(value: &str) -> PolicyEvaluationResult<()> {
    actingcommand_contract::validate_instance_alias(value).map_err(|_| {
        PolicyEvaluationError::invalid(
            "instance alias must contain 1 to 256 UTF-8 bytes without control characters",
        )
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{CatalogDocumentSource, CatalogSources, compile_catalog};

    pub(crate) const NOW: u64 = 3_600_000;

    // Specification criteria: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551152553
    #[test]
    fn timeline_v2_weekly_tables_follow_four_hour_boundaries() {
        const DAY: u64 = 86_400_000;
        let monday = 4 * DAY - 4 * 3_600_000;
        for days in [vec![1_u8, 3, 5], vec![2_u8, 4, 6]] {
            let mut docs = example_documents();
            for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
                doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
            }
            docs.3["events"] = serde_json::json!(days.iter().map(|day| serde_json::json!({
                "id": format!("neutral.day-{day}"), "scope": {"kind":"server","server_id":"fixture-server-a"},
                "event_kind":"activity", "schedule":{"kind":"weekly","weekday":day,"minute_of_day":240,
                    "clock_source":{"kind":"server","timezone_id":"fixed/plus-eight","utc_offset_minutes":480,"dst_offset_minutes":0,"maintenance_drift_ms":0}},
                "duration_ms":DAY, "invalidates_fact_prefixes":[], "validity":{"from_unix_ms":0,"until_unix_ms":null}
            })).collect::<Vec<_>>());
            docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"any","predicates":days.iter().map(|day|
                serde_json::json!({"kind":"timeline_active","event_id":format!("neutral.day-{day}")})).collect::<Vec<_>>()});
            docs.0["tasks"][0]["feedback_stop"] = false_fact();
            let compiled = compile_documents(docs);
            let instance = base_facts().instances.remove(0);
            let context = TimelineQueryContext {
                instance_id: instance.instance_id,
                server_id: instance.server_id,
                game_id: instance.game_id,
            };
            let event_ids = days
                .iter()
                .map(|day| format!("neutral.day-{day}"))
                .collect::<Vec<_>>();
            for day in 1..=7_u8 {
                let start = monday + u64::from(day - 1) * DAY;
                for (now, expected) in [
                    (
                        start - 60_000,
                        days.contains(&(if day == 1 { 7 } else { day - 1 })),
                    ),
                    (start, days.contains(&day)),
                    (start + 20 * 3_600_000, days.contains(&day)),
                    (start + DAY - 1, days.contains(&day)),
                ] {
                    let result = evaluate(
                        &compiled,
                        &base_facts(),
                        &base_resources(),
                        EvaluationTime {
                            unix_ms: now,
                            monotonic_ms: now,
                        },
                        7,
                    )
                    .expect("weekly evaluation");
                    assert_eq!(
                        !result.dispatch_intents.is_empty(),
                        expected,
                        "days={days:?}, now={now}"
                    );
                    assert!(result.next_wake_unix_ms.is_some_and(|wake| wake > now));
                    let inspection = inspect_timeline(
                        &compiled,
                        EvaluationTime {
                            unix_ms: now,
                            monotonic_ms: now,
                        },
                        &context,
                        &event_ids,
                    )
                    .expect("pure weekly inspection");
                    assert_eq!(inspection.catalog_hash, compiled.catalog_hash());
                    assert_eq!(inspection.next_wake_unix_ms, result.next_wake_unix_ms);
                    assert_eq!(
                        inspection
                            .events
                            .iter()
                            .any(|event| event.availability.state == EligibilityState::True),
                        expected
                    );
                    for event in &inspection.events {
                        assert!(event.scope_applies);
                        assert_eq!(
                            event.availability.state == EligibilityState::True,
                            event
                                .availability
                                .active_interval
                                .is_some_and(|(start, end)| start <= now && now < end)
                        );
                    }
                }
            }
        }
        // Same specification: scope, zero-duration and clipped validity share the production owner.
        let mut docs = example_documents();
        for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
            doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
        }
        docs.0["tasks"][0]["trigger"] =
            serde_json::json!({"kind":"timeline_active","event_id":"neutral.window"});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.3["events"] = serde_json::json!([{
            "id":"neutral.window", "scope":{"kind":"server","server_id":"fixture-server-a"},
            "event_kind":"activity", "schedule":{"kind":"at","at_ms":NOW,
                "clock_source":{"kind":"server","timezone_id":"fixed/utc","utc_offset_minutes":0,"dst_offset_minutes":0,"maintenance_drift_ms":0}},
            "duration_ms":1000,"invalidates_fact_prefixes":[],
            "validity":{"from_unix_ms":NOW+100,"until_unix_ms":NOW+900}
        }]);
        let instance = base_facts().instances.remove(0);
        let context = TimelineQueryContext {
            instance_id: instance.instance_id,
            server_id: instance.server_id,
            game_id: instance.game_id,
        };
        for (scope, duration, unavailable) in [
            (
                serde_json::json!({"kind":"server","server_id":"fixture-server-a"}),
                1000,
                false,
            ),
            (
                serde_json::json!({"kind":"instance","instance_id":"fixture-instance-a"}),
                1000,
                false,
            ),
            (
                serde_json::json!({"kind":"game","game_id":context.game_id}),
                1000,
                false,
            ),
            (
                serde_json::json!({"kind":"server","server_id":"other-server"}),
                1000,
                true,
            ),
            (
                serde_json::json!({"kind":"server","server_id":"fixture-server-a"}),
                0,
                true,
            ),
        ] {
            docs.3["events"][0]["scope"] = scope;
            docs.3["events"][0]["duration_ms"] = serde_json::json!(duration);
            let compiled = compile_documents(docs.clone());
            for now in [NOW, NOW + 100, NOW + 899, NOW + 900] {
                let time = EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                };
                let inspected =
                    inspect_timeline(&compiled, time, &context, &["neutral.window".into()])
                        .unwrap();
                let event = &inspected.events[0];
                let active = (NOW + 100..NOW + 900).contains(&now);
                assert_eq!(
                    event.availability.state,
                    if unavailable {
                        EligibilityState::Unknown
                    } else if active {
                        EligibilityState::True
                    } else {
                        EligibilityState::False
                    }
                );
                let produced =
                    evaluate(&compiled, &base_facts(), &base_resources(), time, 7).unwrap();
                assert_eq!(
                    !produced.dispatch_intents.is_empty(),
                    !unavailable && active
                );
                if !unavailable {
                    assert_eq!(
                        event.availability.active_interval,
                        active.then_some((NOW + 100, NOW + 900))
                    );
                    assert_eq!(
                        event.availability.next_wake_unix_ms,
                        if now < NOW + 100 {
                            Some(NOW + 100)
                        } else if active {
                            Some(NOW + 900)
                        } else {
                            None
                        }
                    );
                }
            }
            assert_eq!(
                inspect_timeline(
                    &compiled,
                    EvaluationTime {
                        unix_ms: NOW,
                        monotonic_ms: 0
                    },
                    &context,
                    &["unknown".into()]
                )
                .unwrap_err()
                .code()
                .as_str(),
                "policy_evaluation_input_invalid"
            );
        }
    }

    // Specification criteria: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551152553
    #[test]
    fn timeline_v2_at_window_clips_validity_and_wakes_at_end() {
        let mut docs = example_documents();
        for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
            doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
        }
        docs.0["tasks"][0]["trigger"] =
            serde_json::json!({"kind":"timeline_active","event_id":"neutral.window"});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.3["events"] = serde_json::json!([{
            "id":"neutral.window","scope":{"kind":"server","server_id":"fixture-server-a"},"event_kind":"activity",
            "schedule":{"kind":"at","at_ms":NOW+100,"clock_source":{"kind":"reveal","reveal_source":"evidence:neutral",
                "timezone_id":"fixed/utc","utc_offset_minutes":0,"dst_offset_minutes":0,"maintenance_drift_ms":0}},
            "duration_ms":1000,"invalidates_fact_prefixes":[],"validity":{"from_unix_ms":NOW+200,"until_unix_ms":NOW+900}
        }]);
        for (from, until, open, close) in [
            (NOW + 200, Some(NOW + 900), NOW + 200, NOW + 900),
            (0, None, NOW + 100, NOW + 1100),
        ] {
            docs.3["events"][0]["validity"] =
                serde_json::json!({"from_unix_ms":from,"until_unix_ms":until});
            let compiled = compile_documents(docs.clone());
            for (now, active) in [
                (open - 1, false),
                (open, true),
                (close - 1, true),
                (close, false),
            ] {
                let result = evaluate(
                    &compiled,
                    &base_facts(),
                    &base_resources(),
                    EvaluationTime {
                        unix_ms: now,
                        monotonic_ms: now,
                    },
                    7,
                )
                .expect("bounded evaluation");
                assert_eq!(!result.dispatch_intents.is_empty(), active);
                assert_eq!(
                    result.next_wake_unix_ms,
                    if now < open {
                        Some(open)
                    } else if active {
                        Some(close)
                    } else {
                        None
                    }
                );
                if active {
                    assert_eq!(
                        result.dispatch_intents[0]
                            .prerequisites
                            .facts_fresh_until_unix_ms,
                        Some(close - 1)
                    );
                }
            }
        }
    }

    // Specification criteria: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551152553
    #[test]
    fn timeline_v2_scope_and_expired_instance_windows_do_not_dispatch() {
        let mut docs = example_documents();
        for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
            doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
        }
        docs.0["tasks"][0]["trigger"] =
            serde_json::json!({"kind":"timeline_active","event_id":"neutral.instance"});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.3["events"] = serde_json::json!([{"id":"neutral.instance","scope":{"kind":"instance","instance_id":"fixture-instance-a"},
            "event_kind":"activity","schedule":{"kind":"at","at_ms":NOW,"clock_source":{"kind":"server","timezone_id":"fixed/utc",
                "utc_offset_minutes":0,"dst_offset_minutes":0,"maintenance_drift_ms":0}},"duration_ms":1000,
            "invalidates_fact_prefixes":[],"validity":{"from_unix_ms":NOW,"until_unix_ms":NOW+1000}}]);
        for (scope, allowed) in [
            (
                serde_json::json!({"kind":"instance","instance_id":"fixture-instance-a"}),
                true,
            ),
            (
                serde_json::json!({"kind":"instance","instance_id":"fixture-instance-b"}),
                false,
            ),
            (
                serde_json::json!({"kind":"server","server_id":"fixture-server-a"}),
                true,
            ),
            (
                serde_json::json!({"kind":"server","server_id":"other-server"}),
                false,
            ),
        ] {
            docs.3["events"][0]["scope"] = scope;
            let compiled = compile_documents(docs.clone());
            for (now, active) in [(NOW, allowed), (NOW + 1000, false)] {
                let result = evaluate(
                    &compiled,
                    &base_facts(),
                    &base_resources(),
                    EvaluationTime {
                        unix_ms: now,
                        monotonic_ms: now,
                    },
                    7,
                )
                .expect("scope evaluation");
                assert_eq!(!result.dispatch_intents.is_empty(), active);
            }
        }
        let compiled = compile_documents(docs.clone());
        let mut facts = base_facts();
        facts.instances.clear();
        facts.facts.clear();
        assert!(
            evaluate(
                &compiled,
                &facts,
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW
                },
                7
            )
            .expect("no instance")
            .dispatch_intents
            .is_empty()
        );
        docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"not","predicate":{"kind":"timeline_active","event_id":"neutral.instance"}});
        let compiled = compile_documents(docs);
        assert!(
            evaluate(
                &compiled,
                &base_facts(),
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW
                },
                7
            )
            .expect("unknown scope stays unknown")
            .dispatch_intents
            .is_empty()
        );
    }

    // Specification criteria: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551152553
    #[test]
    fn timeline_v2_zero_duration_and_overflow_fail_closed() {
        let mut docs = example_documents();
        for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
            doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
        }
        docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"not","predicate":{"kind":"timeline_active","event_id":"neutral.zero"}});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.3["events"] = serde_json::json!([{"id":"neutral.zero","scope":{"kind":"server","server_id":"fixture-server-a"},"event_kind":"activity",
            "schedule":{"kind":"interval","every_ms":1,"anchor_ms":0,"clock_source":{"kind":"local"}},"duration_ms":0,
            "invalidates_fact_prefixes":[],"validity":{"from_unix_ms":0,"until_unix_ms":null}}]);
        let compiled = compile_documents(docs.clone());
        assert!(
            evaluate(
                &compiled,
                &base_facts(),
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW
                },
                7
            )
            .expect("zero stays unknown")
            .dispatch_intents
            .is_empty()
        );
        docs.3["events"][0]["duration_ms"] = serde_json::json!(100);
        let compiled = compile_documents(docs);
        for now in [u64::MAX - 50, u64::MAX] {
            let error = evaluate(
                &compiled,
                &base_facts(),
                &base_resources(),
                EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                },
                7,
            )
            .expect_err("overflow must fail visibly");
            assert_eq!(error.code().as_str(), "policy_evaluation_numeric_overflow");
        }
        let event = &compiled.catalog().timeline.events[0];
        let result = timeline_window(
            event,
            EvaluationTime {
                unix_ms: 0,
                monotonic_ms: 0,
            },
        )
        .expect("Unix epoch");
        assert_eq!(result.active, Some((0, 100)));

        // Specification criterion: Workflow #267 POLICY-TIME-VALIDITY-v1.
        let mut docs = example_documents();
        for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
            doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
        }
        let mut predicate = false_fact();
        predicate["value"]["value"] = serde_json::json!(false);
        docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"all","predicates":[predicate, {
            "kind":"outcome","task_id":"fixture.observe","outcome_key":"completed",
            "comparison":"eq","value":{"type":"boolean","value":false}
        }]});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.3["events"] = serde_json::json!([{
            "id":"reset","scope":{"kind":"server","server_id":"fixture-server-a"},
            "event_kind":"reset","schedule":{"kind":"interval","every_ms":100,"anchor_ms":NOW+10,
                "clock_source":{"kind":"server","timezone_id":"fixed/utc","utc_offset_minutes":0,
                    "dst_offset_minutes":0,"maintenance_drift_ms":0}},
            "duration_ms":0,"invalidates_fact_prefixes":["fixture.","outcome.fixture.observe."],
            "validity":{"from_unix_ms":NOW+10,"until_unix_ms":NOW+50}
        }]);
        let mut facts = base_facts();
        facts.outcomes.push(ObservedOutcome {
            task_id: "fixture.observe".to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            outcome_key: "completed".to_owned(),
            value: FactValue::Boolean(false),
            observed_at_unix_ms: NOW,
            expires_at_unix_ms: None,
            activity_window_id: None,
        });
        for duration in [0, 5] {
            docs.3["events"][0]["duration_ms"] = serde_json::json!(duration);
            let compiled = compile_documents(docs.clone());
            for (now, expected) in [
                (NOW, EligibilityState::True),
                (NOW + 10, EligibilityState::Unknown),
                (NOW + 16, EligibilityState::Unknown),
                (NOW + 200, EligibilityState::Unknown),
            ] {
                let time = EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                };
                let evaluation = evaluate(&compiled, &facts, &base_resources(), time, 7).unwrap();
                assert_eq!(evaluation.decisions[0].eligibility, expected);
                if now == NOW {
                    assert_eq!(evaluation.next_wake_unix_ms, Some(NOW + 10));
                    assert_eq!(
                        evaluation.dispatch_intents[0]
                            .prerequisites
                            .facts_fresh_until_unix_ms,
                        Some(NOW + 9)
                    );
                } else {
                    let projected = project_time_validity(&compiled, &facts, time).unwrap();
                    assert!(projected.facts.is_empty());
                    assert!(projected.outcomes.is_empty());
                }
            }
            let mut refreshed = facts.clone();
            refreshed.facts[0].observed_at_unix_ms = NOW + 11;
            refreshed.outcomes[0].observed_at_unix_ms = NOW + 11;
            assert_eq!(
                evaluate(
                    &compiled,
                    &refreshed,
                    &base_resources(),
                    EvaluationTime {
                        unix_ms: NOW + 200,
                        monotonic_ms: NOW + 200,
                    },
                    7
                )
                .unwrap()
                .dispatch_intents
                .len(),
                1
            );
        }
        for scope in [
            serde_json::json!({"kind":"server","server_id":"other-server"}),
            serde_json::json!({"kind":"instance","instance_id":"fixture-instance-b"}),
        ] {
            docs.3["events"][0]["scope"] = scope;
            let compiled = compile_documents(docs.clone());
            assert_eq!(
                evaluate(
                    &compiled,
                    &facts,
                    &base_resources(),
                    EvaluationTime {
                        unix_ms: NOW + 200,
                        monotonic_ms: NOW + 200,
                    },
                    7
                )
                .unwrap()
                .dispatch_intents
                .len(),
                1
            );
        }
    }

    // Specification criteria: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551152553
    #[test]
    fn timeline_v2_generation_and_reason_chain_bind_actual_consumption() {
        let mut docs = example_documents();
        for doc in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
            doc["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
        }
        docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"all","predicates":[due_clock(),
            {"kind":"any","predicates":[{"kind":"timeline_active","event_id":"neutral.window"}, false_fact()]}]});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.3["events"] = serde_json::json!([{"id":"neutral.window","scope":{"kind":"server","server_id":"fixture-server-a"},"event_kind":"activity",
            "schedule":{"kind":"at","at_ms":NOW,"clock_source":{"kind":"server","timezone_id":"fixed/utc",
                "utc_offset_minutes":0,"dst_offset_minutes":0,"maintenance_drift_ms":0}},"duration_ms":1000,
            "invalidates_fact_prefixes":[],"validity":{"from_unix_ms":0,"until_unix_ms":NOW+500}}]);
        let first = compile_documents(docs.clone());
        let result = evaluate(
            &first,
            &base_facts(),
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            7,
        )
        .expect("same evaluator");
        assert_eq!(result.dispatch_intents.len(), 1);
        assert_eq!(
            result.dispatch_intents[0].catalog_hash,
            first.catalog_hash()
        );
        assert_eq!(
            result.dispatch_intents[0]
                .prerequisites
                .facts_fresh_until_unix_ms,
            Some(NOW + 499)
        );
        assert!(
            result.reason_chains[0]
                .reasons
                .iter()
                .any(|reason| reason.outcome.code().as_str() == "timeline_active"
                    && reason.detail.contains("neutral.window"))
        );
        docs.3["events"][0]["validity"]["from_unix_ms"] = serde_json::json!(NOW + 1);
        let second = compile_documents(docs.clone());
        assert_ne!(first.catalog_hash(), second.catalog_hash());
        assert!(
            evaluate(
                &second,
                &base_facts(),
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW
                },
                7
            )
            .expect("changed validity")
            .dispatch_intents
            .is_empty()
        );
        docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"any","predicates":[due_clock(),{"kind":"timeline_active","event_id":"neutral.window"}]});
        let compiled = compile_documents(docs);
        let result = evaluate(
            &compiled,
            &base_facts(),
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            7,
        )
        .expect("short circuit still wakes");
        assert_eq!(result.next_wake_unix_ms, Some(NOW + 1));
        assert_eq!(
            result.dispatch_intents[0]
                .prerequisites
                .facts_fresh_until_unix_ms,
            Some(NOW)
        );
    }

    #[test]
    fn same_inputs_produce_byte_stable_decisions() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let facts = base_facts();
        let resources = base_resources();

        let first = evaluate(
            &catalog,
            &facts,
            &resources,
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            7,
        )
        .expect("first evaluation");
        let second = evaluate(
            &catalog,
            &facts,
            &resources,
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            7,
        )
        .expect("second evaluation");

        assert_eq!(first, second);
        assert_eq!(
            serde_json::to_vec(&first).expect("first JSON"),
            serde_json::to_vec(&second).expect("second JSON")
        );
        assert_eq!(first.dispatch_intents.len(), 1);
        let intent = &first.dispatch_intents[0];
        assert!(intent.decision_id.starts_with("decision:"));
        assert_eq!(intent.catalog_version, 1);
        assert_eq!(intent.fact_snapshot_id, "snapshot:fixture-a");
        assert_eq!(intent.approval_refs, ["approval:fixture-a"]);
        assert!(intent.prerequisites.fencing_required);
        assert_eq!(first.decisions[0].state, SchedulingDecisionState::Selected);
    }

    #[test]
    fn unknown_fact_stays_unknown_and_requests_detection() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "fact",
                "scope": {"kind": "instance", "instance_id": "fixture-instance-a"},
                "fact_key": "fixture.ready",
                "comparison": "eq",
                "value": {"type": "boolean", "value": true},
                "max_age_ms": 1000
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });

        let result = evaluate(
            &catalog,
            &base_facts(),
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            1,
        )
        .expect("evaluation");

        assert_eq!(result.decisions[0].eligibility, EligibilityState::Unknown);
        assert_eq!(result.decisions[0].state, SchedulingDecisionState::Deferred);
        assert_eq!(result.decisions[0].detection_suggestions.len(), 1);
        assert_eq!(
            result.decisions[0].detection_suggestions[0].reason,
            "fact_missing"
        );
        assert!(result.dispatch_intents.is_empty());
    }

    #[test]
    fn record_list_fact_and_ttl_share_the_typed_predicate_surface() {
        let expected = BTreeMap::from([
            (
                "label".to_owned(),
                crate::FactScalar::String("alpha".to_owned()),
            ),
            ("count".to_owned(), crate::FactScalar::Integer(2)),
        ]);
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "fact",
                "scope": {"kind": "server", "server_id": "fixture-server-a"},
                "fact_key": "inventory.items",
                "comparison": "contains",
                "value": {
                    "type": "record_list",
                    "value": [{"label": {"type": "string", "value": "alpha"}, "count": {"type": "integer", "value": 2}}]
                },
                "max_age_ms": null
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.facts.push(ObservedFact {
            scope: ScopeSelector::Server {
                server_id: "fixture-server-a".to_owned(),
            },
            fact_key: "inventory.items".to_owned(),
            value: FactValue::RecordList(vec![expected]),
            observed_at_unix_ms: NOW,
            expires_at_unix_ms: Some(NOW + 5),
            confidence_milli: 900,
        });

        let fresh = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            1,
        )
        .expect("fresh record-list fact");
        assert_eq!(fresh.decisions[0].eligibility, EligibilityState::True);
        assert_eq!(fresh.next_wake_unix_ms, Some(NOW + 6));

        let expired = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW + 6,
                monotonic_ms: NOW + 6,
            },
            1,
        )
        .expect("expired record-list fact");
        assert_eq!(expired.decisions[0].eligibility, EligibilityState::Unknown);
        assert_eq!(
            expired.decisions[0].detection_suggestions[0].reason,
            "fact_expired"
        );
    }

    #[test]
    fn record_deadline_uses_each_item_expiry_and_preserves_unknown_and_blocked_states() {
        const HOUR_MS: u64 = 3_600_000;
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "record_deadline",
                "scope": {"kind": "instance", "instance_id": "fixture-instance-a"},
                "fact_key": "inventory.expiring_items",
                "timestamp_field": "expires_at_unix_ms",
                "within_ms": 48 * HOUR_MS,
                "max_age_ms": 1000
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let evaluate_case = |deadlines: &[u64], observed_at_unix_ms: u64, available: bool| {
            let mut facts = base_facts();
            facts.instances[0].available = available;
            facts.facts.push(ObservedFact {
                scope: ScopeSelector::Instance {
                    instance_id: "fixture-instance-a".to_owned(),
                },
                fact_key: "inventory.expiring_items".to_owned(),
                value: FactValue::RecordList(
                    deadlines
                        .iter()
                        .map(|deadline| {
                            BTreeMap::from([(
                                "expires_at_unix_ms".to_owned(),
                                FactScalar::TimestampMs(*deadline),
                            )])
                        })
                        .collect(),
                ),
                observed_at_unix_ms,
                expires_at_unix_ms: None,
                confidence_milli: 1_000,
            });
            evaluate(
                &catalog,
                &facts,
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW,
                },
                1,
            )
            .expect("record deadline evaluation")
        };

        let within = evaluate_case(
            &[
                NOW + 47 * HOUR_MS,
                NOW + 47 * HOUR_MS + 1,
                NOW + 47 * HOUR_MS + 2,
            ],
            NOW,
            true,
        );
        assert_eq!(within.decisions[0].eligibility, EligibilityState::True);
        assert_eq!(within.dispatch_intents.len(), 1);

        let outside = evaluate_case(&[NOW + 49 * HOUR_MS], NOW, true);
        assert_eq!(outside.decisions[0].eligibility, EligibilityState::False);
        assert!(outside.dispatch_intents.is_empty());
        assert_eq!(outside.next_wake_unix_ms, Some(NOW + 1_001));

        let empty = evaluate_case(&[], NOW, true);
        assert_eq!(empty.decisions[0].eligibility, EligibilityState::False);
        assert!(empty.dispatch_intents.is_empty());

        let stale = evaluate_case(&[NOW + 47 * HOUR_MS], NOW - 1_001, true);
        assert_eq!(stale.decisions[0].eligibility, EligibilityState::Unknown);
        assert_eq!(
            stale.decisions[0].detection_suggestions[0].reason,
            "fact_stale"
        );

        assert!(stale.dispatch_intents.is_empty());

        let unavailable = evaluate_case(&[NOW + 47 * HOUR_MS], NOW, false);
        assert_eq!(unavailable.decisions[0].eligibility, EligibilityState::True);
        assert_eq!(
            unavailable.decisions[0].state,
            SchedulingDecisionState::Blocked
        );
        assert!(unavailable.dispatch_intents.is_empty());
    }

    #[test]
    fn aging_eventually_prevents_lower_priority_starvation() {
        let catalog = two_task_catalog(|tasks| {
            tasks[0]["priority"] = serde_json::json!(100);
            tasks[1]["priority"] = serde_json::json!(0);
            tasks[0]["trigger"] = due_clock();
            tasks[1]["trigger"] = due_clock();
            tasks[0]["feedback_stop"] = false_fact();
            tasks[1]["feedback_stop"] = false_fact();
        });
        let late_time = EvaluationTime {
            unix_ms: 200_000_000,
            monotonic_ms: 200_000_000,
        };
        let mut facts = base_facts();
        facts.tasks = vec![
            TaskRuntimeSnapshot {
                task_id: "fixture.observe".to_owned(),
                instance_id: "fixture-instance-a".to_owned(),
                last_dispatched_unix_ms: None,
                eligible_since_unix_ms: Some(late_time.unix_ms - 1),
                terminal_state: None,
                completed_window: None,
                last_duration_ms: None,
                failure_streak: None,
                expected_runtime_ms: None,
                expected_runtime_runs: None,
                clock_owed: false,
            },
            TaskRuntimeSnapshot {
                task_id: "fixture.observe-secondary".to_owned(),
                instance_id: "fixture-instance-a".to_owned(),
                last_dispatched_unix_ms: None,
                eligible_since_unix_ms: Some(0),
                terminal_state: None,
                completed_window: None,
                last_duration_ms: None,
                failure_streak: None,
                expected_runtime_ms: None,
                expected_runtime_runs: None,
                clock_owed: false,
            },
        ];
        let result =
            evaluate(&catalog, &facts, &base_resources(), late_time, 3).expect("evaluation");

        assert_eq!(
            result.dispatch_intents[0].task_id,
            "fixture.observe-secondary"
        );
    }

    #[test]
    // Also Workflow #308 RT-S1b/S1c (Alice 2026-09-29 answer 3): dynamic target scoring, release, instance isolation.
    fn resource_target_scoring_release_override_and_instance_isolation() {
        // A resource target on instance A names the priority-0 task: the gap outranks the
        // 100-level priority difference, a closed gap releases it, an override supersedes a
        // manual offset, and instance B decides as if A had no policy.
        let catalog = two_task_catalog(|tasks| {
            for task in tasks.iter_mut() {
                task["scope"] =
                    serde_json::json!({"kind": "server", "server_id": "fixture-server-a"});
                task["trigger"] = due_clock();
                task["feedback_stop"] = false_fact();
            }
            tasks[0]["priority"] = serde_json::json!(100);
            tasks[1]["priority"] = serde_json::json!(0);
        });
        let time = EvaluationTime {
            unix_ms: NOW,
            monotonic_ms: NOW,
        };
        let mut facts = base_facts();
        facts.instances.push(InstanceSnapshot {
            instance_id: "fixture-instance-b".to_owned(),
            server_id: "fixture-server-a".to_owned(),
            game_id: "fixture-game-a".to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec!["operation.observe".to_owned()],
            preferred_task_ids: Vec::new(),
        });
        let instance_a = || ScopeSelector::Instance {
            instance_id: "fixture-instance-a".to_owned(),
        };
        // The stored policy exactly as the formal entry checks and encodes it.
        let policy_fact = |mode: &str| {
            let document = format!(
                r#"{{"schema_version":"actingcommand.resource-targets.v1","instance":"fixture-instance-a","valid_until_unix_ms":{},"targets":[{{"id":"primary-floor","resource":"fixture-pool-a","condition":{{"kind":"at_least","amount":100}},"scale":100,"importance_milli":200000,"rule":"shortfall_linear","apply":{{"mode":"{mode}","weight":"score_stage"}},"tasks":["fixture.observe-secondary"]}}]}}"#,
                NOW + 3_600_000
            );
            let parsed = crate::parse_resource_targets(document.as_bytes()).expect("parse");
            let checked =
                crate::check_resource_targets(&parsed, &catalog, &facts, time).expect("check");
            let rows = checked
                .rows
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|(field, value)| {
                            let value = match value {
                                actingcommand_contract::FactScalar::Boolean(value) => {
                                    FactScalar::Boolean(value)
                                }
                                actingcommand_contract::FactScalar::Integer(value) => {
                                    FactScalar::Integer(value)
                                }
                                actingcommand_contract::FactScalar::String(value) => {
                                    FactScalar::String(value)
                                }
                                actingcommand_contract::FactScalar::TimestampMs(value) => {
                                    FactScalar::TimestampMs(value)
                                }
                                actingcommand_contract::FactScalar::DurationMs(value) => {
                                    FactScalar::DurationMs(value)
                                }
                            };
                            (field, value)
                        })
                        .collect()
                })
                .collect();
            ObservedFact {
                scope: instance_a(),
                fact_key: actingcommand_contract::RESOURCE_TARGETS_FACT_KEY.to_owned(),
                value: FactValue::RecordList(rows),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: parsed.document().valid_until_unix_ms,
                confidence_milli: 1_000,
            }
        };
        let (adjust, overriding) = (policy_fact("adjust"), policy_fact("override"));
        // Every pair compared below shares ledger position, snapshot id, instant and seed.
        let evaluate_at = |current: i64, policy: Option<&ObservedFact>, offset: Option<i32>| {
            let mut facts = facts.clone();
            facts.facts.push(ObservedFact {
                scope: instance_a(),
                fact_key: "resource.primary".to_owned(),
                value: FactValue::Integer(current),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: None,
                confidence_milli: 1_000,
            });
            facts.facts.extend(policy.cloned());
            facts
                .priority_offsets
                .extend(offset.map(|offset_milli| PriorityOffset {
                    task_id: "fixture.observe-secondary".to_owned(),
                    instance_id: Some("fixture-instance-a".to_owned()),
                    offset_milli,
                    origin: PriorityOffsetOrigin::Agent,
                    observed_at_unix_ms: NOW,
                }));
            evaluate(&catalog, &facts, &base_resources(), time, 5).expect("target evaluation")
        };
        let winner_on_a = |evaluation: &PolicyEvaluation| {
            evaluation
                .dispatch_intents
                .iter()
                .find(|intent| intent.instance_id == "fixture-instance-a")
                .expect("instance A dispatch")
                .task_id
                .clone()
        };
        let secondary = |evaluation: &PolicyEvaluation| {
            decision_for(
                evaluation,
                "fixture.observe-secondary",
                "fixture-instance-a",
            )
            .clone()
        };
        // A resource target reason names its target by its `resource_target_id` value.
        let reason_detail = |evaluation: &PolicyEvaluation, code: &str, target_id: &str| {
            secondary(evaluation)
                .reasons
                .into_iter()
                .find(|reason| {
                    reason.outcome.code().as_str() == code
                        && reason
                            .outcome
                            .value("resource_target_id")
                            .and_then(serde_json::Value::as_str)
                            == Some(target_id)
                })
                .map(|reason| reason.detail)
        };
        // The decision record names the stored policy; every other record reason must match.
        let without_target_reasons = |evaluation: &PolicyEvaluation| {
            let mut evaluation = evaluation.clone();
            for reasons in evaluation
                .decisions
                .iter_mut()
                .map(|decision| &mut decision.reasons)
                .chain(
                    evaluation
                        .reason_chains
                        .iter_mut()
                        .map(|chain| &mut chain.reasons),
                )
            {
                reasons.retain(|reason| {
                    let code = reason.outcome.code().as_str();
                    !code.starts_with("resource_target_") && code != "decision_record"
                });
            }
            serde_json::to_vec(&evaluation).expect("evaluation bytes")
        };
        let instance_b = |evaluation: &PolicyEvaluation| {
            let intents = evaluation
                .dispatch_intents
                .iter()
                .filter(|intent| intent.instance_id == "fixture-instance-b")
                .collect::<Vec<_>>();
            let chains = evaluation
                .reason_chains
                .iter()
                .filter(|chain| {
                    intents
                        .iter()
                        .any(|intent| intent.decision_id == chain.decision_id)
                })
                .collect::<Vec<_>>();
            let decisions = evaluation
                .decisions
                .iter()
                .filter(|decision| decision.instance_id.as_deref() == Some("fixture-instance-b"))
                .collect::<Vec<_>>();
            serde_json::to_vec(&(decisions, intents, chains)).expect("instance B bytes")
        };

        // Dynamic scoring: s = min(g * 200000 / 100, 1e6) against a 100000 priority lead.
        let mut previous = i64::MAX;
        for (current, effective, winner) in [
            (0, 200_000, "fixture.observe-secondary"),
            (40, 120_000, "fixture.observe-secondary"),
            (60, 80_000, "fixture.observe"),
            (99, 2_000, "fixture.observe"),
        ] {
            let scored = evaluate_at(current, Some(&adjust), None);
            let rank = secondary(&scored).rank.expect("secondary rank");
            assert_eq!(rank.effective_milli, effective, "current={current}");
            assert!(rank.effective_milli <= previous);
            previous = rank.effective_milli;
            assert_eq!(winner_on_a(&scored), winner, "current={current}");
            assert!(reason_detail(&scored, "resource_target_applied", "primary-floor").is_some());
            assert_eq!(
                instance_b(&scored),
                instance_b(&evaluate_at(current, None, None))
            );
        }

        // RT-S1c: each selected chain ends with its dispatch decision record.
        let scored = evaluate_at(0, Some(&adjust), None);
        let selected_chain = |instance: &str| {
            let intent = scored
                .dispatch_intents
                .iter()
                .find(|intent| intent.instance_id == instance)
                .expect("dispatch");
            scored
                .reason_chains
                .iter()
                .find(|chain| chain.id == intent.reason_chain_id)
                .expect("chain")
                .reasons
                .clone()
        };
        let chain = selected_chain("fixture-instance-a");
        let tail = &chain[chain.len() - 5..];
        assert_eq!(
            tail.iter()
                .map(|reason| reason.outcome.code().as_str())
                .collect::<Vec<_>>(),
            [
                "placement_selected",
                "rank_assigned",
                "rank_breakdown",
                "decision_record",
                "decision_candidate_not_selected"
            ]
        );
        assert_eq!(
            tail[4].outcome.value("task_id"),
            Some(&serde_json::json!("fixture.observe"))
        );
        assert!(tail[2].detail.contains(" target=200000 "));
        assert!(tail[3].detail.starts_with("targets=active:"));
        assert!(tail[4].detail.starts_with("why=instance_already_selected "));
        assert_eq!(secondary(&scored).reasons, chain);
        assert!(selected_chain("fixture-instance-b").iter().any(|reason| {
            reason.outcome.code().as_str() == "decision_record"
                && reason.detail.starts_with("targets=none ")
        }));

        // Release: a closed gap decides exactly as no policy, apart from its own reasons.
        let released = evaluate_at(100, Some(&adjust), None);
        assert_eq!(
            without_target_reasons(&released),
            without_target_reasons(&evaluate_at(100, None, None))
        );
        assert!(reason_detail(&released, "resource_target_satisfied", "primary-floor").is_some());
        assert_eq!(
            instance_b(&released),
            instance_b(&evaluate_at(100, None, None))
        );

        // Override: it supersedes the manual offset while the gap is open, and releases it.
        let adjusted = evaluate_at(0, Some(&adjust), Some(-300_000));
        assert_eq!(winner_on_a(&adjusted), "fixture.observe");
        assert_eq!(
            secondary(&adjusted).rank.expect("rank").effective_milli,
            -100_000
        );
        let overridden = evaluate_at(0, Some(&overriding), Some(-300_000));
        assert_eq!(winner_on_a(&overridden), "fixture.observe-secondary");
        assert_eq!(
            secondary(&overridden).rank.expect("rank").effective_milli,
            200_000
        );
        assert!(reason_detail(&overridden, "resource_target_override", "primary-floor").is_some());
        let released = evaluate_at(100, Some(&overriding), Some(-300_000));
        assert_eq!(
            without_target_reasons(&released),
            without_target_reasons(&evaluate_at(100, None, Some(-300_000)))
        );
        assert!(
            reason_detail(&released, "resource_target_satisfied", "primary-floor")
                .is_some_and(|detail| detail.ends_with("; override released"))
        );
        for (evaluation, current) in [(adjusted, 0), (overridden, 0), (released, 100)] {
            assert_eq!(
                instance_b(&evaluation),
                instance_b(&evaluate_at(current, None, Some(-300_000)))
            );
        }
    }

    #[test]
    fn resource_target_valuation_maps_milli_yields_before_rounding() {
        let time = EvaluationTime {
            unix_ms: NOW,
            monotonic_ms: NOW,
        };
        let instance_a = || ScopeSelector::Instance {
            instance_id: "fixture-instance-a".to_owned(),
        };
        // WF345 R4 specification: milli-yields map before rounding, sum within and
        // across resources, and read the same fresh inventory facts for gap weights.
        for (amounts, other, weight, base_score, gap_score) in [
            (vec![400_u64], 0_u64, 1_000_u64, 400_u64, 800_u64),
            (vec![400, 400], 400, 1, 1, 801),
            (vec![0], 0, 1_000, 0, 0),
        ] {
            let mut docs = example_documents();
            for document in [&mut docs.0, &mut docs.1, &mut docs.2, &mut docs.3] {
                document["schema_version"] = serde_json::json!(crate::SCHEDULING_SCHEMA_VERSION_V2);
            }
            for event in docs.3["events"].as_array_mut().unwrap() {
                event["validity"] = serde_json::json!({"from_unix_ms":0,"until_unix_ms":null});
            }
            let mut second_pool = docs.1["pools"][0].clone();
            second_pool["id"] = serde_json::json!("fixture-pool-b");
            docs.1["pools"].as_array_mut().unwrap().push(second_pool);
            for pool in docs.1["pools"].as_array_mut().unwrap() {
                pool["valuation"] = serde_json::json!({"name":"Material","unit":"piece","scale":1,"base_weight_milli":weight});
            }
            docs.0["tasks"][0]["trigger"] = due_clock();
            docs.0["tasks"][0]["feedback_stop"] = false_fact();
            docs.0["tasks"][0]["priority"] = serde_json::json!(0);
            docs.0["tasks"][0]["produces"] = serde_json::json!(amounts.iter().map(|amount|
                serde_json::json!({"pool_id":"fixture-pool-a","direction":"produce","expected_amount_milli":amount,
                    "observation_source":"self_reported","confidence_milli":400})).chain(std::iter::once(
                serde_json::json!({"pool_id":"fixture-pool-b","direction":"produce","expected_amount_milli":other,
                    "observation_source":"self_reported","confidence_milli":1000}))).collect::<Vec<_>>());
            let expected = compile_documents(docs);
            let document = serde_json::json!({
                "schema_version": crate::RESOURCE_TARGETS_SCHEMA_VERSION_V2,
                "instance":"fixture-instance-a", "valid_until_unix_ms":NOW+3_600_000,
                "targets":[{"id":"material-floor","resource":"fixture-pool-a",
                    "condition":{"kind":"at_least","amount":100},"scale":1,"importance_milli":1000,
                    "apply":{"mode":"adjust","weight":"score_stage"}}]
            });
            let parsed =
                crate::parse_resource_targets(&serde_json::to_vec(&document).unwrap()).unwrap();
            let mut inputs = base_facts();
            let checked = crate::check_resource_targets(&parsed, &expected, &inputs, time);
            if amounts.iter().sum::<u64>() == 0 {
                assert!(
                    matches!(checked, Err(crate::ResourceTargetsError::Rejected(ref error))
                    if error.reason == actingcommand_contract::ResourceTargetsRejectionReason::UnmappedTask)
                );
                continue;
            }
            let checked = checked.expect("positive fractional production maps without inventory");
            inputs.facts.push(ObservedFact {
                scope: instance_a(),
                fact_key: actingcommand_contract::RESOURCE_TARGETS_FACT_KEY.to_owned(),
                value: FactValue::RecordList(
                    serde_json::from_value(serde_json::to_value(&checked.rows).unwrap()).unwrap(),
                ),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: Some(NOW + 3_600_000),
                confidence_milli: 1000,
            });
            let policies =
                crate::resource_targets::instance_target_policies(&inputs, time).unwrap();
            for (current, score) in [
                (None, base_score),
                (Some(100), base_score),
                (Some(99), gap_score),
            ] {
                let mut observed = inputs.clone();
                if let Some(current) = current {
                    observed.facts.push(ObservedFact {
                        scope: instance_a(),
                        fact_key: "resource.primary".to_owned(),
                        value: FactValue::Integer(current),
                        observed_at_unix_ms: NOW,
                        expires_at_unix_ms: Some(NOW + 60_000),
                        confidence_milli: 1000,
                    });
                }
                let resolved = crate::resource_targets::resolve_instance_targets(
                    &expected,
                    &observed,
                    &crate::GivenPoolReadings::default(),
                    &std::collections::BTreeSet::new(),
                    &observed.instances[0],
                    &policies["fixture-instance-a"],
                    time,
                )
                .unwrap();
                assert_eq!(
                    resolved
                        .effect("fixture.observe")
                        .resources()
                        .unwrap()
                        .term_milli,
                    score
                );
                let result = evaluate(&expected, &observed, &base_resources(), time, 5).unwrap();
                let decision = decision_for(&result, "fixture.observe", "fixture-instance-a");
                assert!(
                    decision
                        .reasons
                        .iter()
                        .any(
                            |reason| reason.outcome.code().as_str() == "resource_weights"
                                && reason.detail.contains(&format!(" term={score} items="))
                        )
                );
            }
        }
    }

    #[test]
    fn placement_enforces_scope_capability_affinity_and_host_budget() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["scope"] =
                serde_json::json!({"kind": "server", "server_id": "fixture-server-a"});
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.instances.push(InstanceSnapshot {
            instance_id: "fixture-instance-b".to_owned(),
            server_id: "fixture-server-a".to_owned(),
            game_id: "fixture-game-a".to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec!["operation.observe".to_owned()],
            preferred_task_ids: vec!["fixture.observe".to_owned()],
        });
        let mut resources = base_resources();
        resources.hosts[0].cpu_available_milli = 200;
        resources.hosts[0].gpu_available_milli = 100;
        resources.hosts[0].io_available_milli = 300;

        let result = evaluate(
            &catalog,
            &facts,
            &resources,
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            4,
        )
        .expect("evaluation");

        // Workflow #427-B: each run fits the host's 200/100/300 on its own and the round deducts
        // nothing for the other, so both instances are chosen, the preferred one first.
        assert_eq!(result.dispatch_intents.len(), 2);
        assert_eq!(result.dispatch_intents[0].instance_id, "fixture-instance-b");
        assert_eq!(result.dispatch_intents[1].instance_id, "fixture-instance-a");
        assert_eq!(
            result.dispatch_intents[0].prerequisites.activity_profile_id,
            "fixture-activity-game"
        );
        let instance_a = decision_for(&result, "fixture.observe", "fixture-instance-a");
        let instance_b = decision_for(&result, "fixture.observe", "fixture-instance-b");
        assert_eq!(instance_a.state, SchedulingDecisionState::Selected);
        assert_eq!(instance_b.state, SchedulingDecisionState::Selected);
    }

    #[test]
    fn contention_penalizes_heavier_load_in_ranking() {
        let catalog = two_task_catalog(|tasks| {
            for task in tasks.iter_mut() {
                task["priority"] = serde_json::json!(0);
                task["trigger"] = due_clock();
                task["feedback_stop"] = false_fact();
            }
            tasks[0]["load_profile"] = serde_json::json!({"kind": "heavy"});
            tasks[1]["load_profile"] = serde_json::json!({"kind": "light"});
        });
        let mut resources = base_resources();
        resources.hosts[0].host_responsiveness_basis_points = 6_000;
        resources.hosts[0].third_party_pressure_basis_points = 5_000;

        let result = evaluate(
            &catalog,
            &base_facts(),
            &resources,
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            4,
        )
        .expect("evaluation");

        assert_eq!(result.dispatch_intents.len(), 1);
        assert_eq!(
            result.dispatch_intents[0].task_id,
            "fixture.observe-secondary"
        );
        let light = decision_for(&result, "fixture.observe-secondary", "fixture-instance-a")
            .rank
            .as_ref()
            .expect("light rank");
        let heavy = decision_for(&result, "fixture.observe", "fixture-instance-a")
            .rank
            .as_ref()
            .expect("heavy rank");
        assert!(heavy.contention_penalty > light.contention_penalty);
    }

    #[test]
    fn heavy_scene_concurrency_budget_blocks_another_heavy_dispatch() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
            tasks["tasks"][0]["load_profile"] = serde_json::json!({"kind": "heavy"});
        });
        let mut resources = base_resources();
        resources.hosts[0].heavy_dispatch_limit = 1;
        resources.hosts[0].active_heavy_dispatches = 1;

        let result = evaluate(
            &catalog,
            &base_facts(),
            &resources,
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            4,
        )
        .expect("evaluation");

        assert!(result.dispatch_intents.is_empty());
        assert!(
            result.decisions[0]
                .reasons
                .iter()
                .any(|reason| reason.outcome.code().as_str() == "heavy_scene_budget_exhausted")
        );
    }

    #[test]
    fn outcomes_and_dispatches_remain_instance_scoped() {
        // Specification criterion: Workflow #267 POLICY-TIME-VALIDITY-v1.
        let mut docs = example_documents();
        docs.0["tasks"][0]["scope"] =
            serde_json::json!({"kind": "server", "server_id": "fixture-server-a"});
        docs.0["tasks"][0]["trigger"] = due_clock();
        for profile in docs.2["profiles"].as_array_mut().expect("profiles") {
            profile["windows"][0]["start_minute_of_day"] = serde_json::json!(0);
            profile["windows"][0]["end_minute_of_day"] = serde_json::json!(0);
        }
        let catalog = compile_documents(docs.clone());
        let mut facts = base_facts();
        facts.instances.push(InstanceSnapshot {
            instance_id: "fixture-instance-b".to_owned(),
            server_id: "fixture-server-a".to_owned(),
            game_id: "fixture-game-a".to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec!["operation.observe".to_owned()],
            preferred_task_ids: Vec::new(),
        });
        facts.outcomes = vec![
            ObservedOutcome {
                task_id: "fixture.observe".to_owned(),
                instance_id: "fixture-instance-a".to_owned(),
                outcome_key: "completed".to_owned(),
                value: FactValue::Boolean(true),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: None,
                activity_window_id: Some("fixture-activity-a:0:0".to_owned()),
            },
            ObservedOutcome {
                task_id: "fixture.observe".to_owned(),
                instance_id: "fixture-instance-b".to_owned(),
                outcome_key: "completed".to_owned(),
                value: FactValue::Boolean(false),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: None,
                activity_window_id: Some("fixture-activity-game:0:0".to_owned()),
            },
        ];

        let result = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            9,
        )
        .expect("evaluation");

        assert_eq!(result.dispatch_intents.len(), 1);
        assert_eq!(result.dispatch_intents[0].instance_id, "fixture-instance-b");
        let instance_a = decision_for(&result, "fixture.observe", "fixture-instance-a");
        let instance_b = decision_for(&result, "fixture.observe", "fixture-instance-b");
        assert_eq!(instance_a.eligibility, EligibilityState::False);
        assert_eq!(instance_a.state, SchedulingDecisionState::Blocked);
        assert_eq!(instance_b.eligibility, EligibilityState::True);
        assert_eq!(instance_b.state, SchedulingDecisionState::Selected);
        for alias in [
            "Neutral.Instance".to_owned(),
            format!(" {} ", "é".repeat(127)),
            " ".to_owned(),
        ] {
            let mut aliased = facts.clone();
            aliased.instances[1].instance_id = alias.clone();
            aliased.outcomes[1].instance_id = alias.clone();
            aliased.tasks.push(TaskRuntimeSnapshot {
                task_id: "fixture.observe".to_owned(),
                instance_id: alias.clone(),
                last_dispatched_unix_ms: None,
                eligible_since_unix_ms: None,
                terminal_state: None,
                completed_window: None,
                last_duration_ms: None,
                failure_streak: None,
                expected_runtime_ms: None,
                expected_runtime_runs: None,
                clock_owed: false,
            });
            let result = evaluate(
                &catalog,
                &aliased,
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW,
                },
                9,
            )
            .expect("registered alias evaluation");
            assert_eq!(result.dispatch_intents.len(), 1);
            assert_eq!(result.dispatch_intents[0].instance_id, alias);
            aliased.instances[1].instance_id.push('\n');
            assert!(
                evaluate(
                    &catalog,
                    &aliased,
                    &base_resources(),
                    EvaluationTime {
                        unix_ms: NOW,
                        monotonic_ms: NOW
                    },
                    9
                )
                .is_err()
            );
        }

        let time = EvaluationTime {
            unix_ms: NOW,
            monotonic_ms: NOW,
        };
        for window_id in [None, Some("fixture-activity-a:-1:0".to_owned())] {
            let mut historical = facts.clone();
            historical.outcomes[0].activity_window_id = window_id;
            let result = evaluate(&catalog, &historical, &base_resources(), time, 9).unwrap();
            assert_eq!(
                result.dispatch_intents.len(),
                2,
                "first dispatch follows trigger"
            );
        }
        let mut historical = serde_json::to_value(&facts).unwrap();
        for outcome in historical["outcomes"].as_array_mut().unwrap() {
            outcome
                .as_object_mut()
                .unwrap()
                .remove("activity_window_id");
            outcome
                .as_object_mut()
                .unwrap()
                .remove("expires_at_unix_ms");
        }
        let historical: EvaluationFacts = serde_json::from_value(historical).unwrap();
        assert!(
            historical
                .outcomes
                .iter()
                .all(|outcome| outcome.activity_window_id.is_none())
        );
        assert_eq!(
            evaluate(&catalog, &historical, &base_resources(), time, 9)
                .unwrap()
                .dispatch_intents
                .len(),
            2
        );

        // No mapped consumer: only a settled execution in this window enables stop.
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        let unmapped = compile_documents(docs);
        assert!(
            unmapped
                .referenced_outcome_keys("fixture.observe")
                .is_empty()
        );
        let mut unmapped_facts = facts.clone();
        unmapped_facts.outcomes.clear();
        unmapped_facts.facts[0].value = FactValue::Boolean(true);
        unmapped_facts.tasks.push(TaskRuntimeSnapshot {
            task_id: "fixture.observe".to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            last_dispatched_unix_ms: None,
            eligible_since_unix_ms: None,
            terminal_state: Some(TaskTerminalState::Succeeded),
            completed_window: None,
            last_duration_ms: None,
            failure_streak: None,
            expected_runtime_ms: None,
            expected_runtime_runs: None,
            clock_owed: false,
        });
        assert_eq!(
            evaluate(&unmapped, &unmapped_facts, &base_resources(), time, 9)
                .unwrap()
                .dispatch_intents
                .len(),
            2
        );
        unmapped_facts.tasks[0].completed_window = Some(CompletedActivityWindow {
            window_id: "fixture-activity-a:0:0".to_owned(),
            completed_at_unix_ms: NOW,
        });
        let stopped = evaluate(&unmapped, &unmapped_facts, &base_resources(), time, 9).unwrap();
        assert_eq!(stopped.dispatch_intents.len(), 1);
        assert_eq!(
            stopped.dispatch_intents[0].instance_id,
            "fixture-instance-b"
        );
        unmapped_facts.facts.clear();
        let unknown = evaluate(&unmapped, &unmapped_facts, &base_resources(), time, 9).unwrap();
        assert_eq!(
            decision_for(&unknown, "fixture.observe", "fixture-instance-a").eligibility,
            EligibilityState::Unknown
        );

        let next_day = EvaluationTime {
            unix_ms: NOW + 86_400_000,
            monotonic_ms: NOW + 86_400_000,
        };
        assert_eq!(
            evaluate(&catalog, &facts, &base_resources(), next_day, 9)
                .unwrap()
                .dispatch_intents
                .len(),
            2
        );
        let mut profile = catalog.catalog().activity.profiles[0].clone();
        profile.windows[0].weekdays = vec![4];
        profile.windows[0].start_minute_of_day = 22 * 60;
        profile.windows[0].end_minute_of_day = 2 * 60;
        let before_midnight = activity_window_at(&profile, 23 * 3_600_000)
            .unwrap()
            .unwrap();
        let after_midnight = activity_window_at(&profile, 25 * 3_600_000)
            .unwrap()
            .unwrap();
        assert_eq!(before_midnight, after_midnight);
        assert_eq!(after_midnight.window_id, "fixture-activity-a:0:0");
        assert!(
            activity_window_at(&profile, 26 * 3_600_000)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn unavailable_instance_is_explicitly_blocked() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.instances[0].available = false;

        let result = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            10,
        )
        .expect("evaluation");

        assert_eq!(result.decisions[0].eligibility, EligibilityState::True);
        assert_eq!(result.decisions[0].state, SchedulingDecisionState::Blocked);
        assert_eq!(
            result.decisions[0].reasons[1].outcome.code().as_str(),
            "instance_unavailable"
        );
        assert!(result.dispatch_intents.is_empty());
    }

    #[test]
    fn dispatch_intent_pins_fact_freshness_and_loop_budget() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "fact",
                "scope": {"kind": "instance", "instance_id": "fixture-instance-a"},
                "fact_key": "fixture.ready",
                "comparison": "eq",
                "value": {"type": "boolean", "value": true},
                "max_age_ms": 1000
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.facts.push(ObservedFact {
            scope: ScopeSelector::Instance {
                instance_id: "fixture-instance-a".to_owned(),
            },
            fact_key: "fixture.ready".to_owned(),
            value: FactValue::Boolean(true),
            observed_at_unix_ms: NOW,
            expires_at_unix_ms: None,
            confidence_milli: 1_000,
        });

        let result = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            11,
        )
        .expect("evaluation");
        let prerequisites = &result.dispatch_intents[0].prerequisites;

        assert_eq!(prerequisites.facts_fresh_until_unix_ms, Some(NOW + 1_000));
        assert_eq!(prerequisites.activity_profile_id, "fixture-activity-a");
        assert_eq!(prerequisites.daily_limit, Some(24));
        assert_eq!(prerequisites.window_iteration_limit, Some(4));
        assert_eq!(prerequisites.max_runtime_ms, Some(300_000));
    }

    #[test]
    fn resource_projection_and_deadline_contribute_typed_urgency() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "resource_projection",
                "pool_id": "fixture-pool-a",
                "comparison": "greater_than_or_equal",
                "value": 90
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
            tasks["tasks"][0]["consumes"] = serde_json::json!([{
                "pool_id": "fixture-pool-a",
                "direction": "consume",
                "amount": 1,
                "observation_source": "scan_verified",
                "confidence_milli": 1000
            }]);
            tasks["tasks"][0]["produces"] = serde_json::json!([]);
        });
        let mut resources = base_resources();
        resources.pools[0].value = 100;

        let result = evaluate(
            &catalog,
            &base_facts(),
            &resources,
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            5,
        )
        .expect("evaluation");

        assert_eq!(result.decisions[0].eligibility, EligibilityState::True);
        assert!(
            result.decisions[0]
                .rank
                .as_ref()
                .expect("rank")
                .urgency_milli
                > 0
        );

        let mut docs = example_documents();
        docs.0 = serde_json::to_value(&catalog.catalog().tasks).unwrap();
        docs.1["pools"][0]["projection"] = serde_json::json!({"kind":"none"});
        for (deadline, expected_urgency) in [(NOW + 10 * 86_400_000, 0), (NOW, 1000)] {
            docs.2["profiles"][0]["goals"][0]["deadline_unix_ms"] = serde_json::json!(deadline);
            let catalog = compile_documents(docs.clone());
            let result = evaluate(
                &catalog,
                &base_facts(),
                &resources,
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW,
                },
                5,
            )
            .unwrap();
            assert_eq!(result.decisions[0].eligibility, EligibilityState::True);
            assert_eq!(
                result.decisions[0].rank.as_ref().unwrap().urgency_milli,
                expected_urgency
            );
        }
    }

    #[test]
    fn resource_projection_exposes_its_next_change_as_a_wake() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "resource_projection",
                "pool_id": "fixture-pool-a",
                "comparison": "greater_than_or_equal",
                "value": 11
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });

        let result = evaluate(
            &catalog,
            &base_facts(),
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            12,
        )
        .expect("evaluation");

        assert_eq!(result.decisions[0].eligibility, EligibilityState::False);
        assert_eq!(result.next_wake_unix_ms, Some(NOW + 360_000));

        let mut fixed_docs = example_documents();
        fixed_docs.0 = serde_json::to_value(&catalog.catalog().tasks).unwrap();
        fixed_docs.1["pools"][0]["projection"] = serde_json::json!({"kind":"none"});
        let fixed = compile_documents(fixed_docs);
        for now in [NOW, NOW + 360_000] {
            let result = evaluate(
                &fixed,
                &base_facts(),
                &base_resources(),
                EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                },
                12,
            )
            .unwrap();
            assert_eq!(result.decisions[0].eligibility, EligibilityState::False);
            // The catalog's daily reset still wakes the evaluator at 04:00.
            assert_eq!(result.next_wake_unix_ms, Some(240 * 60_000));
        }
        let spec = &fixed.catalog().pools.pools[0];
        let capacity = spec.capacity.constant().expect("a constant capacity");
        let bound = PoolBound::Constant(capacity);
        let mut snapshot = base_resources().pools.remove(0);
        for value in [0, 10, capacity] {
            snapshot.value = value;
            assert_eq!(
                project_pool_value(spec, bound, &snapshot, NOW + 86_400_000).unwrap(),
                value
            );
        }
        snapshot.value = capacity + 1;
        assert!(project_pool_value(spec, bound, &snapshot, NOW).is_err());

        // LIVE-FACT-POOL-v1: one scoped observation supplies predicate and pool freshness.
        let mut docs = example_documents();
        docs.0["tasks"][0]["trigger"] = serde_json::json!({"kind":"all","predicates":[
            {"kind":"resource_projection","pool_id":"fixture-pool-a","comparison":"greater_than_or_equal","value":11},
            {"kind":"fact","scope":docs.1["pools"][0]["scope"].clone(),"fact_key":"resource.current","comparison":"greater_than_or_equal","value":{"type":"integer","value":11},"max_age_ms":null}
        ]});
        docs.0["tasks"][0]["feedback_stop"] = false_fact();
        docs.1["pools"][0]["observation"] =
            serde_json::json!({"kind":"fact","fact_key":"resource.current"});
        docs.1["pools"][0]["value_source"] =
            serde_json::json!({"kind":"ledger_fact","minimum_confidence_milli":900});
        let scope: ScopeSelector =
            serde_json::from_value(docs.1["pools"][0]["scope"].clone()).unwrap();
        for projection in [
            docs.1["pools"][0]["projection"].clone(),
            serde_json::json!({"kind":"none"}),
        ] {
            docs.1["pools"][0]["projection"] = projection;
            let catalog = compile_documents(docs.clone());
            let mut facts = base_facts();
            facts.facts.push(ObservedFact {
                scope: scope.clone(),
                fact_key: "resource.current".into(),
                value: FactValue::Integer(11),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: Some(NOW + 100),
                confidence_milli: 900,
            });
            let mut inputs = base_resources();
            inputs.pools.clear();
            let resources = project_fact_pools(&catalog, &facts, &inputs);
            assert_eq!(
                (
                    resources.pools[0].value,
                    resources.pools[0].observed_at_unix_ms
                ),
                (11, NOW)
            );
            for (now, eligible) in [
                (NOW, true),
                (NOW + 100, true),
                (NOW + 101, false),
                (NOW + 360_000, false),
            ] {
                let result = evaluate(
                    &catalog,
                    &facts,
                    &resources,
                    EvaluationTime {
                        unix_ms: now,
                        monotonic_ms: now,
                    },
                    12,
                )
                .unwrap();
                assert_eq!(!result.dispatch_intents.is_empty(), eligible);
                if eligible {
                    assert_eq!(
                        result.dispatch_intents[0]
                            .prerequisites
                            .facts_fresh_until_unix_ms,
                        Some(NOW + 100)
                    );
                }
            }
            for (value, confidence) in [
                (FactValue::Integer(11), 899),
                (FactValue::Boolean(true), 900),
                (FactValue::Integer(-1), 900),
                (FactValue::Integer(i64::MAX), 900),
            ] {
                let record = facts.facts.last_mut().unwrap();
                record.value = value;
                record.confidence_milli = confidence;
                assert!(
                    project_fact_pools(&catalog, &facts, &inputs)
                        .pools
                        .is_empty()
                );
            }
            let record = facts.facts.last_mut().unwrap();
            record.value = FactValue::Integer(11);
            record.confidence_milli = 900;
            record.scope = ScopeSelector::Instance {
                instance_id: "other-instance".into(),
            };
            assert!(
                project_fact_pools(&catalog, &facts, &inputs)
                    .pools
                    .is_empty()
            );
            facts.facts.pop();
            assert!(
                project_fact_pools(&catalog, &facts, &inputs)
                    .pools
                    .is_empty()
            );
        }
    }

    #[test]
    fn clock_trigger_uses_last_dispatch_and_returns_next_wake() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.tasks.push(TaskRuntimeSnapshot {
            task_id: "fixture.observe".to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            last_dispatched_unix_ms: Some(NOW),
            eligible_since_unix_ms: Some(NOW),
            terminal_state: None,
            completed_window: None,
            last_duration_ms: None,
            failure_streak: None,
            expected_runtime_ms: None,
            expected_runtime_runs: None,
            clock_owed: false,
        });

        let result = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            6,
        )
        .expect("evaluation");

        assert_eq!(result.decisions[0].eligibility, EligibilityState::False);
        assert_eq!(result.next_wake_unix_ms, Some(NOW + 3_600_000));
        let preload = result.preload_hint.expect("preload hint");
        assert_eq!(preload.task_id, "fixture.observe");
        assert_eq!(
            preload.package_ref,
            catalog.catalog().tasks.tasks[0].procedure_ref
        );
        assert_eq!(preload.not_before_unix_ms, NOW + 3_600_000);
        // WF342 P specification: an ended Runtime round restores the normal trigger gate.
        let retries = BTreeSet::from([(
            "fixture.observe".to_owned(),
            "fixture-instance-a".to_owned(),
        )]);
        let no_retries = BTreeSet::new();
        for (pairs, last_dispatch, should_dispatch) in [
            (&retries, Some(NOW), true),
            (&no_retries, Some(NOW), false),
            (&no_retries, None, true),
        ] {
            facts.tasks[0].last_dispatched_unix_ms = last_dispatch;
            let result = evaluate_with_immediate_retries::<PolicyEvaluationError>(
                &catalog,
                &facts,
                &base_resources(),
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW,
                },
                6,
                pairs,
                |_| Ok(CandidateEligibility::Eligible),
            )
            .expect("trigger with Runtime retry eligibility");
            assert_eq!(!result.dispatch_intents.is_empty(), should_dispatch);
        }
    }

    #[test]
    fn cooldown_defers_an_otherwise_due_task() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
            tasks["tasks"][0]["cooldown_ms"] = serde_json::json!(1_000);
        });
        let mut facts = base_facts();
        facts.tasks.push(TaskRuntimeSnapshot {
            task_id: "fixture.observe".to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            last_dispatched_unix_ms: Some(NOW - 100),
            eligible_since_unix_ms: Some(NOW - 100),
            terminal_state: None,
            completed_window: None,
            last_duration_ms: None,
            failure_streak: None,
            expected_runtime_ms: None,
            expected_runtime_runs: None,
            clock_owed: false,
        });

        let result = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            6,
        )
        .expect("evaluation");

        assert!(result.dispatch_intents.is_empty());
        assert_eq!(result.decisions[0].state, SchedulingDecisionState::Deferred);
        assert_eq!(result.next_wake_unix_ms, Some(NOW + 900));
    }

    #[test]
    fn local_clock_uses_monotonic_coordinate_and_projects_to_unix() {
        let schedule = ClockSchedule::Interval {
            clock_source: ClockSource::Local,
            every_ms: 100,
            anchor_ms: 0,
        };

        assert_eq!(
            schedule_occurrences(
                &schedule,
                EvaluationTime {
                    unix_ms: 10_000,
                    monotonic_ms: 250,
                }
            )
            .expect("local clock"),
            (Some(9_950), Some(10_050))
        );
    }

    // Workflow #372 K1: the due and next clock occurrence of one pair.
    #[test]
    fn clock_slot_view_reads_due_and_next_trigger_clocks() {
        const DAY: u64 = 86_400_000;
        const MINUTE: u64 = 60_000;
        // Minute `minute` of local day `day` (0 = yesterday, 1 = today) at UTC+09:00.
        let at = |day: u64, minute: u64| (20_000 + day) * DAY - 540 * MINUTE + minute * MINUTE;
        let daily = |minutes: &[u16]| PredicateSpec::Clock {
            schedule: ClockSchedule::Daily {
                clock_source: ClockSource::Server {
                    timezone_id: "fixture/zone".to_owned(),
                    utc_offset_minutes: 540,
                    dst_offset_minutes: 0,
                    maintenance_drift_ms: 0,
                },
                minutes_of_day: minutes.to_vec(),
            },
            missed: None,
        };
        let interval = |every_ms: u64| PredicateSpec::Clock {
            schedule: ClockSchedule::Interval {
                clock_source: ClockSource::Local,
                every_ms,
                anchor_ms: 0,
            },
            missed: None,
        };
        let dependency = PredicateSpec::DependencyCompleted {
            task_id: "fixture.head".to_owned(),
            terminal_states: vec![TaskTerminalState::Succeeded],
            since_own_run: None,
        };
        let two_slots = daily(&[360, 1140]);
        let one_slot = daily(&[390]);
        let compiled = catalog(|_| {});
        let mut task = compiled.catalog().tasks.tasks[0].clone();
        for (case, trigger, last, now, expected) in [
            (
                "second slot due after the first was served",
                two_slots.clone(),
                Some(at(1, 365)),
                at(1, 1140) + 30_000,
                Some((Some(at(1, 1140)), Some(at(2, 360)))),
            ),
            (
                "second slot served",
                two_slots,
                Some(at(1, 1140) + 10_000),
                at(1, 1140) + 30_000,
                Some((None, Some(at(2, 360)))),
            ),
            (
                "owed slot before the day's own slot",
                one_slot.clone(),
                Some(at(0, 367)),
                at(1, 367),
                Some((Some(at(0, 390)), Some(at(1, 390)))),
            ),
            (
                "no dispatch history",
                one_slot.clone(),
                None,
                at(1, 367),
                Some((Some(at(0, 390)), Some(at(1, 390)))),
            ),
            (
                "any: greatest due and least next",
                PredicateSpec::Any {
                    predicates: vec![daily(&[360]), daily(&[1140])],
                },
                None,
                at(1, 1140) + 30_000,
                Some((Some(at(1, 1140)), Some(at(2, 360)))),
            ),
            (
                "a negated clock is ignored",
                PredicateSpec::All {
                    predicates: vec![
                        one_slot.clone(),
                        PredicateSpec::Not {
                            predicate: Box::new(daily(&[1140])),
                        },
                    ],
                },
                Some(at(0, 367)),
                at(1, 367),
                Some((Some(at(0, 390)), Some(at(1, 390)))),
            ),
            (
                "all: a clock beside a dependency",
                PredicateSpec::All {
                    predicates: vec![one_slot.clone(), dependency.clone()],
                },
                Some(at(0, 367)),
                at(1, 367),
                Some((Some(at(0, 390)), Some(at(1, 390)))),
            ),
            (
                "only a negated clock",
                PredicateSpec::Not {
                    predicate: Box::new(one_slot.clone()),
                },
                None,
                at(1, 367),
                None,
            ),
            ("no clock", dependency, None, at(1, 367), None),
            (
                "interval under one hour",
                interval(60_000),
                None,
                at(1, 367),
                None,
            ),
            (
                "interval under one hour beside a daily clock",
                PredicateSpec::Any {
                    predicates: vec![one_slot, interval(60_000)],
                },
                None,
                at(1, 367),
                None,
            ),
            (
                "hourly interval",
                interval(3_600_000),
                None,
                at(1, 30),
                Some((Some(at(1, 0)), Some(at(1, 60)))),
            ),
        ] {
            task.trigger = trigger;
            let state = TaskRuntimeSnapshot {
                task_id: task.id.clone(),
                instance_id: "fixture-instance-a".to_owned(),
                last_dispatched_unix_ms: last,
                eligible_since_unix_ms: None,
                terminal_state: None,
                completed_window: None,
                last_duration_ms: None,
                failure_streak: None,
                expected_runtime_ms: None,
                expected_runtime_runs: None,
                clock_owed: false,
            };
            let time = EvaluationTime {
                unix_ms: now,
                monotonic_ms: now,
            };
            let view = clock_slot_view(&task, last.map(|_| &state), time).expect(case);
            assert_eq!(
                view.map(|view| (view.due_occurrence, view.next_occurrence)),
                expected,
                "{case}"
            );
        }
    }

    // Workflow #361 R7: a UTC `daily` clock at the given minutes of the day, with
    // `missed: skip_after` of `grace_ms` when one is given.
    fn r7_daily(minutes: &[u16], grace_ms: Option<u64>) -> PredicateSpec {
        PredicateSpec::Clock {
            schedule: ClockSchedule::Daily {
                clock_source: ClockSource::Server {
                    timezone_id: "fixture/utc".to_owned(),
                    utc_offset_minutes: 0,
                    dst_offset_minutes: 0,
                    maintenance_drift_ms: 0,
                },
                minutes_of_day: minutes.to_vec(),
            },
            missed: grace_ms.map(|grace_ms| MissedSlotRule::SkipAfter { grace_ms }),
        }
    }

    // Workflow #361 R7: `hour:minute` UTC of day `day` (0 = yesterday, 1 = today).
    const fn r7_at(day: u64, hour: u64, minute: u64) -> u64 {
        (20_000 + day) * 86_400_000 + hour * 3_600_000 + minute * 60_000
    }

    fn r7_time(now: u64) -> EvaluationTime {
        EvaluationTime {
            unix_ms: now,
            monotonic_ms: now,
        }
    }

    // The fixture pair's snapshot with its last dispatch, `None` for a pair never dispatched.
    fn r7_state(last_dispatched_unix_ms: Option<u64>) -> TaskRuntimeSnapshot {
        TaskRuntimeSnapshot {
            task_id: "fixture.observe".to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            last_dispatched_unix_ms,
            eligible_since_unix_ms: None,
            terminal_state: None,
            completed_window: None,
            last_duration_ms: None,
            failure_streak: None,
            expected_runtime_ms: None,
            expected_runtime_runs: None,
            clock_owed: false,
        }
    }

    // One predicate evaluated for the fixture pair at `now`, and the reasons it added.
    fn r7_evaluate(
        predicate: &PredicateSpec,
        last_dispatched_unix_ms: Option<u64>,
        now: u64,
    ) -> (PredicateEvaluation, Vec<DecisionReason>) {
        let mut reasons = Vec::new();
        let result = evaluate_predicate(
            predicate,
            Some(&r7_state(last_dispatched_unix_ms)),
            OwnWindow::default(),
            &ScopeSelector::Instance {
                instance_id: "fixture-instance-a".to_owned(),
            },
            &base_facts(),
            &BTreeMap::new(),
            &PoolValues {
                values: BTreeMap::new(),
                booked: BTreeMap::new(),
                given: &GivenPoolReadings::default(),
                unread: BTreeSet::new(),
                stopped: BTreeSet::new(),
                produced: BTreeSet::new(),
            },
            r7_time(now),
            &BTreeMap::new(),
            &mut reasons,
        )
        .unwrap_or_else(|error| panic!("the clock evaluates at {now}: {error}"));
        (result, reasons)
    }

    // The one reason an expired clock adds: clock_occurrence_expired with its occurrence and
    // its grace.
    fn assert_expired_reason(reasons: &[DecisionReason], occurrence: u64, grace_ms: u64) {
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        let outcome = &reasons[0].outcome;
        assert!(outcome.is(PolicyCode::ClockOccurrenceExpired), "{outcome}");
        assert_eq!(
            outcome.value("occurrence_unix_ms"),
            Some(&serde_json::json!(occurrence)),
            "{outcome}"
        );
        assert_eq!(
            outcome.value("grace_ms"),
            Some(&serde_json::json!(grace_ms)),
            "{outcome}"
        );
    }

    // Workflow #361 R7, row R7-T1 (M361 addendum of 2026-10-15): `daily [06:30]` with
    // `missed {skip_after, 7 200 000}`, last dispatched yesterday at 06:35. Today's 06:30 is due
    // at 06:31 and at 08:29:59.999; at 08:30:00.000 it is not, with the reason
    // clock_occurrence_expired {06:30, 7 200 000} and the next wake tomorrow at 06:30. Without
    // `missed` the same three times are all due, as before R7.
    #[test]
    fn r7_t1_a_missed_clock_is_due_only_inside_its_grace() {
        let last = Some(r7_at(0, 6, 35));
        let missed = r7_daily(&[390], Some(7_200_000));
        for now in [r7_at(1, 6, 31), r7_at(1, 8, 30) - 1] {
            let (result, reasons) = r7_evaluate(&missed, last, now);
            assert_eq!(result.truth, PredicateTruth::True, "due at {now}");
            assert!(reasons.is_empty(), "{reasons:?}");
        }
        let (result, reasons) = r7_evaluate(&missed, last, r7_at(1, 8, 30));
        assert_eq!(result.truth, PredicateTruth::False);
        assert_eq!(result.next_wake_unix_ms, Some(r7_at(2, 6, 30)));
        assert_expired_reason(&reasons, r7_at(1, 6, 30), 7_200_000);

        let plain = r7_daily(&[390], None);
        for now in [r7_at(1, 6, 31), r7_at(1, 8, 30) - 1, r7_at(1, 8, 30)] {
            let (result, reasons) = r7_evaluate(&plain, last, now);
            assert_eq!(
                result.truth,
                PredicateTruth::True,
                "due at {now} without missed"
            );
            assert!(reasons.is_empty(), "{reasons:?}");
        }
    }

    // Workflow #361 R7, row R7-T2: at 06:31 the due clock of R7-T1 wakes, and stays fresh, until
    // 08:30, the instant its grace runs out.
    #[test]
    fn r7_t2_a_due_missed_clock_wakes_and_stays_fresh_until_its_grace_ends() {
        let (result, _) = r7_evaluate(
            &r7_daily(&[390], Some(7_200_000)),
            Some(r7_at(0, 6, 35)),
            r7_at(1, 6, 31),
        );
        assert_eq!(result.truth, PredicateTruth::True);
        assert_eq!(result.next_wake_unix_ms, Some(r7_at(1, 8, 30)));
        assert_eq!(result.fresh_until_unix_ms, Some(r7_at(1, 8, 30)));
    }

    // Workflow #361 R7, row R7-T3: a pair with no dispatch history follows the same rule, which
    // is its whole first-run bound: 07:00 is due, 09:00 is not.
    #[test]
    fn r7_t3_a_first_run_is_due_only_inside_the_grace() {
        let missed = r7_daily(&[390], Some(7_200_000));
        let (result, reasons) = r7_evaluate(&missed, None, r7_at(1, 7, 0));
        assert_eq!(result.truth, PredicateTruth::True);
        assert!(reasons.is_empty(), "{reasons:?}");
        let (result, reasons) = r7_evaluate(&missed, None, r7_at(1, 9, 0));
        assert_eq!(result.truth, PredicateTruth::False);
        assert_expired_reason(&reasons, r7_at(1, 6, 30), 7_200_000);
    }

    // Workflow #361 R7, row R7-T4: `any(clock [06:00] {missed 3 600 000}, clock [19:00])` at
    // 07:30, last dispatched the day before at 18:05. Today's 06:00 expired; yesterday's 19:00,
    // whose clock has no `missed`, is still due, so the trigger is due through it, and the
    // clock-slot view's due occurrence is yesterday's 19:00.
    #[test]
    fn r7_t4_an_expired_clock_leaves_the_trigger_due_through_a_clock_without_missed() {
        let trigger = PredicateSpec::Any {
            predicates: vec![r7_daily(&[360], Some(3_600_000)), r7_daily(&[1140], None)],
        };
        let last = Some(r7_at(0, 18, 5));
        let now = r7_at(1, 7, 30);
        let (result, reasons) = r7_evaluate(&trigger, last, now);
        assert_eq!(result.truth, PredicateTruth::True);
        assert_expired_reason(&reasons, r7_at(1, 6, 0), 3_600_000);

        let mut task = catalog(|_| {}).catalog().tasks.tasks[0].clone();
        task.trigger = trigger;
        let view = clock_slot_view(&task, Some(&r7_state(last)), r7_time(now))
            .expect("the clock-slot view reads")
            .expect("both clocks count");
        assert_eq!(view.due_occurrence, Some(r7_at(0, 19, 0)));
    }

    // Workflow #361 R7, row R7-T8: the clock-slot view never names an expired occurrence. For
    // R7-T1's clock, today's 06:30 is the due occurrence at 08:29:59.999 and there is none at
    // 08:30; the next occurrence is tomorrow's 06:30 at both. Without `missed` today's 06:30
    // is still due at 08:30.
    #[test]
    fn r7_t8_the_clock_slot_view_never_names_an_expired_occurrence() {
        let mut task = catalog(|_| {}).catalog().tasks.tasks[0].clone();
        let state = r7_state(Some(r7_at(0, 6, 35)));
        let view = |task: &TaskSpec, now: u64| {
            clock_slot_view(task, Some(&state), r7_time(now))
                .expect("the clock-slot view reads")
                .map(|view| (view.due_occurrence, view.next_occurrence))
        };
        task.trigger = r7_daily(&[390], Some(7_200_000));
        assert_eq!(
            view(&task, r7_at(1, 8, 30) - 1),
            Some((Some(r7_at(1, 6, 30)), Some(r7_at(2, 6, 30))))
        );
        assert_eq!(
            view(&task, r7_at(1, 8, 30)),
            Some((None, Some(r7_at(2, 6, 30))))
        );
        task.trigger = r7_daily(&[390], None);
        assert_eq!(
            view(&task, r7_at(1, 8, 30)),
            Some((Some(r7_at(1, 6, 30)), Some(r7_at(2, 6, 30))))
        );
    }

    #[test]
    fn server_clock_applies_dst_and_maintenance_drift() {
        let schedule = ClockSchedule::Daily {
            clock_source: ClockSource::Server {
                timezone_id: "fixture/zone".to_owned(),
                utc_offset_minutes: 540,
                dst_offset_minutes: 60,
                maintenance_drift_ms: 3_600_000,
            },
            minutes_of_day: vec![0],
        };

        assert_eq!(
            schedule_occurrences(
                &schedule,
                EvaluationTime {
                    unix_ms: 86_400_000,
                    monotonic_ms: 86_400_000,
                }
            )
            .expect("server clock"),
            (Some(54_000_000), Some(140_400_000))
        );
    }

    #[test]
    fn server_clock_accepts_independently_bounded_utc_and_dst_offsets() {
        for (utc_offset_minutes, dst_offset_minutes, expected) in [
            (
                crate::MIN_UTC_OFFSET_MINUTES,
                crate::MIN_DST_OFFSET_MINUTES,
                -960,
            ),
            (
                crate::MAX_UTC_OFFSET_MINUTES,
                crate::MAX_DST_OFFSET_MINUTES,
                960,
            ),
        ] {
            let coordinate = ClockCoordinate::new(
                &ClockSource::Server {
                    timezone_id: "fixture/zone".to_owned(),
                    utc_offset_minutes,
                    dst_offset_minutes,
                    maintenance_drift_ms: 0,
                },
                EvaluationTime {
                    unix_ms: NOW,
                    monotonic_ms: NOW,
                },
            )
            .expect("bounded clock coordinate");
            assert_eq!(coordinate.utc_offset_minutes, expected);
        }
    }

    #[test]
    fn stale_fact_is_not_silently_false() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = serde_json::json!({
                "kind": "fact",
                "scope": {"kind": "instance", "instance_id": "fixture-instance-a"},
                "fact_key": "fixture.ready",
                "comparison": "eq",
                "value": {"type": "boolean", "value": true},
                "max_age_ms": 100
            });
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.facts.push(ObservedFact {
            scope: ScopeSelector::Instance {
                instance_id: "fixture-instance-a".to_owned(),
            },
            fact_key: "fixture.ready".to_owned(),
            value: FactValue::Boolean(true),
            observed_at_unix_ms: NOW - 101,
            expires_at_unix_ms: None,
            confidence_milli: 1_000,
        });

        let result = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            7,
        )
        .expect("evaluation");

        assert_eq!(result.decisions[0].eligibility, EligibilityState::Unknown);
        assert_eq!(
            result.decisions[0].detection_suggestions[0].reason,
            "fact_stale"
        );

        // Specification criterion: outcome TTL shares the fact freshness boundary.
        let mut docs = example_documents();
        docs.0["tasks"][0]["trigger"] = serde_json::json!({
            "kind":"outcome","task_id":"fixture.observe","outcome_key":"completed",
            "comparison":"eq","value":{"type":"boolean","value":true}
        });
        let compiled = compile_documents(docs);
        facts.outcomes.push(ObservedOutcome {
            task_id: "fixture.observe".to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            outcome_key: "completed".to_owned(),
            value: FactValue::Boolean(true),
            observed_at_unix_ms: NOW,
            expires_at_unix_ms: Some(NOW + 10),
            activity_window_id: None,
        });
        for (now, expected) in [
            (NOW, EligibilityState::True),
            (NOW + 10, EligibilityState::True),
            (NOW + 11, EligibilityState::Unknown),
        ] {
            let result = evaluate(
                &compiled,
                &facts,
                &base_resources(),
                EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                },
                7,
            )
            .unwrap();
            assert_eq!(result.decisions[0].eligibility, expected);
            if expected == EligibilityState::True {
                assert_eq!(
                    result.dispatch_intents[0]
                        .prerequisites
                        .facts_fresh_until_unix_ms,
                    Some(NOW + 10)
                );
                assert_eq!(result.next_wake_unix_ms, Some(NOW + 11));
            } else {
                assert_eq!(
                    result.decisions[0].detection_suggestions[0].reason,
                    "outcome_expired"
                );
            }
        }
    }

    #[test]
    fn invalid_snapshots_fail_loud_before_any_intent() {
        let catalog = catalog(|tasks| {
            tasks["tasks"][0]["trigger"] = due_clock();
            tasks["tasks"][0]["feedback_stop"] = false_fact();
        });
        let mut facts = base_facts();
        facts.instances[0].host_id = "missing-host".to_owned();

        let error = evaluate(
            &catalog,
            &facts,
            &base_resources(),
            EvaluationTime {
                unix_ms: NOW,
                monotonic_ms: NOW,
            },
            8,
        )
        .expect_err("invalid host reference");

        assert_eq!(error.code().as_str(), "policy_evaluation_input_invalid");
        assert!(error.message().contains("missing host"));
    }

    /// P-1 G10 (Workflow #386 SR-6a; model-sched-rules.md v1.4.2 §8.2 item 2): the close of a
    /// round in which one path left a decision without any reason, the programming error the
    /// evaluator guards against. `fixture.observe` was selected on `fixture-instance-a`;
    /// `fixture.observe-secondary` reached the close of the round on the same instance without a
    /// reason. No catalog or input reaches this state through `evaluate`, so the round is built
    /// here and closed by the evaluator's own `append_decision_records`.
    pub(crate) fn round_with_a_decision_left_without_a_reason()
    -> PolicyEvaluationResult<(Vec<TaskDecision>, Vec<DecisionReasonChain>)> {
        let rank = TaskRank {
            priority: 100,
            aging_ms: 0,
            strategic_weight_milli: 1_000,
            urgency_milli: 0,
            load_cost_milli: 300,
            contention_penalty: 0,
            total_score: 101_000_000,
            effective_milli: 0,
        };
        let mut selected = TaskWork::new(
            "fixture.observe".to_owned(),
            "fixture-instance-a".to_owned(),
        );
        selected.eligibility = EligibilityState::True;
        selected.state = SchedulingDecisionState::Selected;
        selected.reasons = vec![
            reason(
                PolicyCode::TaskEligible,
                "trigger passed and feedback stop did not fire",
            ),
            reason(
                PolicyCode::PlacementSelected,
                "instance 'fixture-instance-a' satisfies scope, capability, affinity, and host budget",
            ),
            reason(
                PolicyCode::RankAssigned,
                "deterministic total score 101000000",
            ),
        ];
        selected.record = Some(RankRecord {
            base_total: rank.total_score,
            stage: None,
            resources: None,
            promoted: false,
            affinity: false,
            tie_breaker: 1,
            tie: TieKey::runtime_task(),
            chain_head: None,
            benefit: None,
        });
        selected.rank = Some(rank);
        let mut reason_chains = vec![DecisionReasonChain {
            id: "reason:fixture-round".to_owned(),
            decision_id: "decision:fixture-round".to_owned(),
            reasons: selected.reasons.clone(),
        }];
        let mut work = vec![
            selected,
            TaskWork::new(
                "fixture.observe-secondary".to_owned(),
                "fixture-instance-a".to_owned(),
            ),
        ];
        append_decision_records(&mut work, &mut reason_chains, &[(0, 0)], &BTreeMap::new())?;
        Ok((
            work.into_iter().map(TaskDecision::from).collect(),
            reason_chains,
        ))
    }

    pub(crate) fn decision_for<'a>(
        evaluation: &'a PolicyEvaluation,
        task_id: &str,
        instance_id: &str,
    ) -> &'a TaskDecision {
        evaluation
            .decisions
            .iter()
            .find(|decision| {
                decision.task_id == task_id && decision.instance_id.as_deref() == Some(instance_id)
            })
            .expect("task/instance decision")
    }

    fn catalog(mutator: impl FnOnce(&mut serde_json::Value)) -> CompiledCatalog {
        let mut documents = example_documents();
        mutator(&mut documents.0);
        compile_documents(documents)
    }

    pub(crate) fn two_task_catalog(
        mutator: impl FnOnce(&mut Vec<serde_json::Value>),
    ) -> CompiledCatalog {
        let mut documents = example_documents();
        let mut second = documents.0["tasks"][0].clone();
        second["id"] = serde_json::json!("fixture.observe-secondary");
        second["procedure_ref"] = serde_json::json!("procedure.observe-secondary");
        second["instance_overrides"] = serde_json::json!([]);
        documents.0["tasks"]
            .as_array_mut()
            .expect("tasks array")
            .push(second);
        let tasks = documents.0["tasks"].as_array_mut().expect("tasks array");
        mutator(tasks);
        compile_documents(documents)
    }

    fn example_documents() -> (
        serde_json::Value,
        serde_json::Value,
        serde_json::Value,
        serde_json::Value,
    ) {
        (
            serde_json::from_slice(include_bytes!(
                "../../../contracts/scheduling/examples/catalog-a/tasks.json"
            ))
            .expect("tasks"),
            serde_json::from_slice(include_bytes!(
                "../../../contracts/scheduling/examples/catalog-a/pools.json"
            ))
            .expect("pools"),
            serde_json::from_slice(include_bytes!(
                "../../../contracts/scheduling/examples/catalog-a/activity.json"
            ))
            .expect("activity"),
            serde_json::from_slice(include_bytes!(
                "../../../contracts/scheduling/examples/catalog-a/timeline.json"
            ))
            .expect("timeline"),
        )
    }

    fn compile_documents(
        documents: (
            serde_json::Value,
            serde_json::Value,
            serde_json::Value,
            serde_json::Value,
        ),
    ) -> CompiledCatalog {
        compile_catalog(&CatalogSources {
            tasks: CatalogDocumentSource::new(
                "memory://fixture/tasks.json",
                serde_json::to_vec(&documents.0).expect("tasks bytes"),
            ),
            pools: CatalogDocumentSource::new(
                "memory://fixture/pools.json",
                serde_json::to_vec(&documents.1).expect("pools bytes"),
            ),
            activity: CatalogDocumentSource::new(
                "memory://fixture/activity.json",
                serde_json::to_vec(&documents.2).expect("activity bytes"),
            ),
            timeline: CatalogDocumentSource::new(
                "memory://fixture/timeline.json",
                serde_json::to_vec(&documents.3).expect("timeline bytes"),
            ),
            selection: None,
        })
        .expect("compiled catalog")
    }

    pub(crate) fn due_clock() -> serde_json::Value {
        serde_json::json!({
            "kind": "clock",
            "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": 3600000, "anchor_ms": 0}
        })
    }

    pub(crate) fn false_fact() -> serde_json::Value {
        serde_json::json!({
            "kind": "fact",
            "scope": {"kind": "instance", "instance_id": "fixture-instance-a"},
            "fact_key": "fixture.completed",
            "comparison": "eq",
            "value": {"type": "boolean", "value": true},
            "max_age_ms": null
        })
    }

    pub(crate) fn base_facts() -> EvaluationFacts {
        EvaluationFacts {
            ledger_position: 42,
            fact_snapshot_id: "snapshot:fixture-a".to_owned(),
            facts: vec![ObservedFact {
                scope: ScopeSelector::Instance {
                    instance_id: "fixture-instance-a".to_owned(),
                },
                fact_key: "fixture.completed".to_owned(),
                value: FactValue::Boolean(false),
                observed_at_unix_ms: NOW,
                expires_at_unix_ms: None,
                confidence_milli: 1_000,
            }],
            outcomes: Vec::new(),
            tasks: Vec::new(),
            instances: vec![InstanceSnapshot {
                instance_id: "fixture-instance-a".to_owned(),
                server_id: "fixture-server-a".to_owned(),
                game_id: "fixture-game-a".to_owned(),
                host_id: "fixture-host-a".to_owned(),
                available: true,
                capability_operation_ids: vec!["operation.observe".to_owned()],
                preferred_task_ids: Vec::new(),
            }],
            priority_offsets: Vec::new(),
        }
    }

    pub(crate) fn base_resources() -> EvaluationResources {
        EvaluationResources {
            pools: vec![PoolValueSnapshot {
                pool_id: "fixture-pool-a".to_owned(),
                value: 10,
                observed_at_unix_ms: NOW,
            }],
            hosts: vec![HostResourceSnapshot {
                host_id: "fixture-host-a".to_owned(),
                cpu_available_milli: 1_000,
                gpu_available_milli: 1_000,
                io_available_milli: 1_000,
                host_responsiveness_basis_points: 10_000,
                third_party_pressure_basis_points: 0,
                heavy_dispatch_limit: 1,
                active_heavy_dispatches: 0,
                heavy_threshold_milli: crate::DEFAULT_HEAVY_THRESHOLD_MILLI,
            }],
        }
    }
}
