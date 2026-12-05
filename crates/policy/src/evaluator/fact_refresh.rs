// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #384 D2-S4 (`rd-1009/d2/model-d2-fact-refresh.md` v1.4.2 §3.3, §3.4, §3.7, §3.9,
//! §6 S4): the scheduler's fact refresh. A realistic instance fact (a `resource.` or
//! `inventory.` key, which recognition writes) that a candidate reads and that is unknown never
//! fails the round: the instance's recognition maintenance package R_I is dispatched to read it,
//! through the instance's one queue like every policy dispatch, and the candidate is deferred
//! under one registered reason per key until the reading lands and a later round scores it.
//!
//! - Demand comes from the candidates that passed the closure's positions 1-2 (an operator
//!   pause, a holder, a waiting claim or a takeover cooldown): on an instance held there the
//!   candidates carry that reason alone and nothing is collected (§3.4 step 1). Workflow #411
//!   ruling 77 A: a task whose undecided trigger or feedback stop read an unknown key there
//!   carries that reason too, last, so it never waits under a bare undecided trigger; the
//!   reading follows once the hold ends.
//! - R_I is requested for the unknown keys its marks write; it inherits the highest rank of the
//!   candidates it unlocks (their catalog rank and manual offset) and competes with the other
//!   candidates of its instance (§3.4).
//! - Its gates: the minimum interval between two of its dispatches, the backoff after a failed
//!   one, the rest after `max_consecutive_failures` failures in a row (Workflow #490 FR-1: a rest
//!   that grows with the row, ends by itself and ends at once when another task's scheduled run
//!   on the instance succeeds after the latest failure), its daily limit, placement, the host
//!   budget and the Runtime's admission preview (§3.4, §3.9). Each affected candidate takes the
//!   first row of §3.7 that matches.
//! - IDLE-1P (#405): R_I on an instance the idle action closed waits for the instance's next
//!   wake unless a candidate it unlocks is due ([`IdleClosed`]); its own gates' wakes stay on R_I
//!   and never become its candidates' wakes there (review M-1).
//! - #503 REFRESH-MISS (the coordinator's rulings of 12-05): a key R_I's successful runs in a row
//!   left unknown waits a time of its own before R_I is requested for it again, twice as long
//!   after each such run, at most two hours ([`RefreshRun`], `key_wait`); the key's candidates
//!   wait under `fact_refresh_unresolved` until then, and every other key keeps its own pace.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use actingcommand_contract::ReaderProblem;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_selection_policy::UnknownReason;

use super::{
    ActivityWindowOccurrence, DecisionReason, DetectionSuggestion, EligibilityState,
    EvaluationFacts, EvaluationTime, HostView, InstanceSnapshot, LeftOutFacts, ObservedFact,
    PlacementCandidate, PolicyEvaluationError, PolicyEvaluationResult, RankRecord, ResourceLoad,
    SchedulingDecisionState, TaskRank, TaskRuntimeSnapshot, TaskWork, TieKey, UnknownReasonToken,
    activity_window_at, deterministic_tie_breaker, min_wake, reason, reason_with,
    select_activity_profile, snapshot_expected_runtime, unknown_token,
};
use crate::codes::{PolicyCode, RefreshLimit};
use crate::{
    ActivityProfile, FailureAction, FailurePolicy, LoadProfile, LoopBudget, OperationRef,
    PredicateSpec, ScopeSelector, TaskSpec, TaskTerminalState,
};

/// The reserved task identity of a recognition maintenance package's dispatch (D2 model §3.4):
/// a catalog task id starts with a lowercase letter or a digit, so it never names one. The
/// dispatch's clocks (last dispatch, terminal state, failure streak) are kept per (this id,
/// instance) like a catalog task's.
pub const FACT_REFRESH_TASK_ID: &str = "_fact_refresh";
/// The Runtime-owned procedure of a fact refresh dispatch; its package is the instance's bound
/// recognition maintenance package (`instances[].recognition_package`).
pub const FACT_REFRESH_PROCEDURE_REF: &str = "_fact_refresh";
/// The Runtime-owned operation of a fact refresh dispatch: every instance with a bound reader
/// provides it.
pub const FACT_REFRESH_OPERATION_ID: &str = "_fact_refresh";
/// The fact refresh task spec's nominal duration, the shipped default of
/// `scheduling.fact_refresh.expected_duration_ms`. SCH-M ED-2: a fact refresh dispatch reserves
/// the configured duration ([`FactRefreshSettings::expected_duration_ms`]) or the expected
/// duration E of its reader's package; a dispatch record that names no duration reserved this
/// one. A reservation estimate, never a bound: the run's own package bounds how long it takes.
pub const FACT_REFRESH_EXPECTED_DURATION_MS: u64 = 60_000;
/// The task runtime a fact refresh may reserve in one activity window: high enough never to bind,
/// since the fact refresh settings, not the task's loop budget, limit how often R_I runs.
const FACT_REFRESH_WINDOW_RUNTIME_MS: u64 = u32::MAX as u64;
/// Workflow #490 FR-1 (the coordinator's ruling 1 on board #490): the longest rest after failed
/// runs in a row, two hours, whatever `failure_backoff_ms` and the row's length give.
const FAILURE_REST_MAX_MS: u64 = 7_200_000;

/// The `scheduling.fact_refresh.*` settings an evaluation reads (D2 model §3.4), as in effect
/// when the cycle starts: a change applies from the next round on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactRefreshSettings {
    /// Off: a realistic key nobody reads is `fact_refresh_unbound(reader_problem=disabled)`.
    pub enabled: bool,
    /// The least time between two R_I dispatches on one instance.
    pub min_interval_ms: u64,
    /// The most R_I dispatches on one instance in one activity day.
    pub daily_limit: u32,
    /// The least time from a failed R_I run to the next R_I dispatch; Workflow #490 FR-1: also
    /// the unit of the rest after failed runs in a row (twice it at the threshold).
    pub failure_backoff_ms: u64,
    /// The failed R_I runs in a row from which R_I rests (Workflow #490 FR-1: a rest that grows
    /// with the row and ends by itself, `failure_rest_until`).
    pub max_consecutive_failures: u32,
    /// SCH-M ED-2 (§3.4 D-12): the declared duration D of an R_I dispatch
    /// (`scheduling.fact_refresh.expected_duration_ms`); the snapshot's E replaces it.
    pub expected_duration_ms: u64,
}

/// One instance's recognition maintenance package R_I (D2 model §3.2), as the Runtime start
/// kept its binding, with what the Runtime counts for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactRefreshReader {
    pub instance_id: String,
    pub package_id: String,
    /// The keys its reading marks write.
    pub marked_keys: BTreeSet<String>,
    /// The R_I dispatches admitted on the instance in its current activity day.
    pub dispatched_today: u32,
    /// The code R_I's latest run failed with, while no success has followed it.
    pub last_failure_code: Option<Code>,
    /// Why the binding cannot serve now (its marks could not be read): every key it would read
    /// is `fact_refresh_unbound` with this reader problem.
    pub problem: Option<ReaderProblem>,
    /// #503 REFRESH-MISS: R_I's settled runs on the instance, in the order of their admission, as
    /// the host's dispatch journal holds them at the evaluation's ledger position (the pair's
    /// latest admitted dispatches), but those admitted before the latest check of the scheduler
    /// workbench that found a game in use's package files changed. Memory only.
    pub runs: Vec<RefreshRun>,
}

/// #503 REFRESH-MISS (the coordinator's rulings of 12-05): one settled run of an instance's R_I,
/// as the host's dispatch journal holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshRun {
    /// Its dispatch's admission instant (what the pair's task snapshot names as
    /// `last_dispatched_unix_ms` while it is the latest).
    pub dispatched_at_unix_ms: u64,
    /// When its run ended (its execution's observation).
    pub ended_at_unix_ms: u64,
    /// Whether it settled as a success; a failed or stopped run is no miss of any key.
    pub succeeded: bool,
    /// The keys its reason chain requested (`fact_refresh_requested`).
    pub requested_keys: BTreeSet<String>,
}

/// What keeps the scheduler from an instance as a cycle starts: the closure's positions 1-2 (an
/// operator scheduling pause; a holder, a waiting claim or a takeover cooldown), with the
/// reason and wake the closure gives a candidate there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceHold {
    pub reason: DecisionReason,
    pub next_wake_unix_ms: Option<u64>,
}

/// IDLE-1P (#405): an instance the Runtime's idle action closed, or is closing, as the cycle
/// starts. Its R_I waits for the instance's next wake unless a candidate it unlocks is due: a
/// reading alone never brings a closed game back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleClosed {
    /// The `gate_code` of `fact_refresh_pending` on every candidate that waits for R_I.
    pub gate: Code,
    /// The reason R_I's own decision carries.
    pub reason: DecisionReason,
}

/// Workflow #384 D2-S4: what one evaluation's fact refresh reads besides the evaluation inputs.
/// Memory only: none of it enters a snapshot or decision identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactRefreshInputs {
    pub settings: FactRefreshSettings,
    /// The bound readers, one per instance at most.
    pub readers: Vec<FactRefreshReader>,
    /// L (D2 model §3.1): when this Runtime finished loading the instance facts. `None` reads
    /// every settled R_I run as one of this Runtime's.
    pub instance_facts_loaded_at_unix_ms: Option<u64>,
    /// Per instance alias, the closure's positions 1-2 that hold it as the cycle starts.
    pub instance_holds: BTreeMap<String, InstanceHold>,
    /// IDLE-1P (#405): per instance alias, the instances the idle action closed as the cycle
    /// starts.
    pub idle_closed: BTreeMap<String, IdleClosed>,
}

/// The task spec a fact refresh dispatch is admitted, budgeted and settled under, the same for
/// every instance. Its loop budget never binds: the scheduler applies the fact refresh
/// settings before admission (so a setting changed while the Runtime runs never makes a
/// recorded admission disagree with the spec). Its failures never retry or pause: the
/// scheduler backs off and rests R_I by the settings (D2 model §3.9 item 1). Workflow #490 FR-1:
/// a severe failure still settles as a pause, as any task's does, but the Runtime's admission
/// never holds a pair of this task by it (`contracts/policy-suspension.md`, "Lifting (R19)").
pub fn fact_refresh_task() -> &'static TaskSpec {
    static TASK: OnceLock<TaskSpec> = OnceLock::new();
    TASK.get_or_init(|| TaskSpec {
        id: FACT_REFRESH_TASK_ID.to_owned(),
        // Only an instance scope is compared with a dispatch's instance; this one names none.
        scope: ScopeSelector::Game {
            game_id: FACT_REFRESH_TASK_ID.to_owned(),
        },
        entrypoint: OperationRef {
            operation_id: FACT_REFRESH_OPERATION_ID.to_owned(),
        },
        procedure_ref: FACT_REFRESH_PROCEDURE_REF.to_owned(),
        priority: 0,
        // Never evaluated: the scheduler requests R_I for the keys candidates read.
        trigger: PredicateSpec::All {
            predicates: Vec::new(),
        },
        feedback_stop: PredicateSpec::Any {
            predicates: Vec::new(),
        },
        consumes: Vec::new(),
        produces: Vec::new(),
        on_failure: FailurePolicy {
            action: FailureAction::Continue,
            retry_limit: 0,
            retry_backoff_ms: 0,
            escalation_threshold: u16::MAX,
        },
        sensitive: false,
        next_run_clamp_ms: 0,
        yield_points: Vec::new(),
        expected_duration_ms: FACT_REFRESH_EXPECTED_DURATION_MS,
        cooldown_ms: 0,
        load_profile: LoadProfile::Light,
        // Keep `daily_limit` written (SS-3, register §1.212). The recognition maintenance daily
        // throttle, safety bound S4 (`scheduling.fact_refresh.daily_limit`), compares
        // `FactRefreshReader::dispatched_today` with its limit, and the host reads that count from
        // the `task_daily` counter (`PolicyControlState::task_daily_count`). Admission keeps
        // that counter only for a task that writes `daily_limit`. Without this item the count
        // would stay 0 and the throttle would never hold. SS-9 must keep this item or give the
        // throttle a counter of its own.
        loop_budget: Some(LoopBudget {
            daily_limit: Some(u32::MAX),
            window_iteration_limit: Some(u32::MAX),
            max_runtime_ms: Some(FACT_REFRESH_WINDOW_RUNTIME_MS),
        }),
        strategic_weight_milli: 0,
        instance_overrides: Vec::new(),
        value_milli: None,
        continues_from: None,
        dispatch_parameters: None,
        reserves: None,
        // SS-2b: the Runtime's own reading task is never judged by net benefit.
        benefit_judged: None,
        benefit_realization: None,
        benefit_limited: None,
        benefit_fixed_value_milli: None,
        // Workflow #437 ORD-1a: the Runtime's own reading declares no longest queue wait; on a
        // device of several it waits with the order's default.
        max_queue_wait_ms: None,
        // Workflow #455 G-R2s: the Runtime's own reading task runs no package of a game root's
        // bundle, so no composer marks it.
        irreversible_reach: None,
        // Workflow #500 SV-2: nor does it carry a rule's variable values.
        variables: None,
    })
}

/// One unknown realistic key a candidate read (model §3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RefreshKey {
    pub(super) fact_key: String,
    pub(super) unknown_reason: UnknownReason,
    /// The gate or term that read it, when a selection document did.
    pub(super) rule_id: Option<String>,
}

/// A candidate deferred for the unknown realistic keys it read, and the rank it lends R_I: its
/// catalog rank with its manual offset (model §3.4, "排名").
#[derive(Debug)]
pub(super) struct AffectedCandidate {
    pub(super) work_index: usize,
    pub(super) instance_id: String,
    pub(super) keys: Vec<RefreshKey>,
    pub(super) rank: TaskRank,
    /// It read the keys through a catalog predicate, so it never reached the closure: on a held
    /// instance it keeps its state and gains the hold's reason after its own (ruling 77 A).
    pub(super) predicate: bool,
    /// #455 RR3e fix round 1 (register §1.560, ruling 2): the net-benefit gate held it as not
    /// positive (`policy_benefit_nonpositive`) while a goal that covers it waits on a pool a run
    /// left unread. It is not due, though its trigger is true and its feedback stop false: on an
    /// instance the idle action closed it lets R_I go on no more than an undecided predicate does.
    pub(super) held_not_positive: bool,
}

/// What kept R_I from a dispatch this round, by the class the table of model §3.7 reads.
#[derive(Debug, Clone, Copy)]
pub(super) enum RefreshGate {
    /// Row 4: a limit (the daily limit, the failure pause, placement, the activity window).
    Limit {
        limit: RefreshLimit,
        gate: Option<Code>,
        wake: Option<u64>,
    },
    /// Row 6: anything else, for now.
    Temporary {
        gate: Option<Code>,
        wake: Option<u64>,
    },
}

impl RefreshGate {
    /// The same gate with no wake (IDLE-1P, review M-1: what an idle-held plan's candidates read).
    const fn without_wake(self) -> Self {
        match self {
            Self::Limit { limit, gate, .. } => Self::Limit {
                limit,
                gate,
                wake: None,
            },
            Self::Temporary { gate, .. } => Self::Temporary { gate, wake: None },
        }
    }
}

/// One instance's fact refresh this round.
#[derive(Debug)]
pub(super) struct RefreshPlan {
    instance_id: String,
    package_id: String,
    /// R_I's work entry.
    work_index: usize,
    /// The affected candidates and the keys of each that R_I reads.
    affected: Vec<(usize, Vec<RefreshKey>)>,
    /// A gate met before the allocation; R_I then took no part in it.
    pre_gate: Option<RefreshGate>,
    /// R_I's clocks on the instance.
    state: Option<TaskRuntimeSnapshot>,
    /// The code of R_I's latest failure, when its latest run failed.
    last_failure_code: Option<Code>,
    /// IDLE-1P (#405, review M-1): the instance is idle-closed and no candidate R_I reads for is
    /// due, whatever R_I's own gates say: its candidates take no wake from R_I's gate.
    idle_held: bool,
}

/// What [`plan`] reads.
pub(super) struct PlanContext<'a> {
    pub(super) inputs: &'a FactRefreshInputs,
    pub(super) facts: &'a EvaluationFacts,
    pub(super) profiles: &'a [ActivityProfile],
    pub(super) hosts: &'a BTreeMap<&'a str, HostView>,
    pub(super) task_states: &'a BTreeMap<(&'a str, &'a str), &'a TaskRuntimeSnapshot>,
    pub(super) time: EvaluationTime,
    pub(super) seed: u64,
}

/// The unknown realistic keys an undecided catalog predicate read in the scope of exactly
/// `instance` (model §3.3, "目录谓词"): a server or game scope cannot be refreshed by a reading,
/// and a key outside the realistic families is an instruction nobody gave. #428 S168-LB1a: nor is
/// a key the Runtime's projection left out for the instance (`left_out`), whose record list holds
/// more rows than the evaluation reads: a reading cannot shorten it.
pub(super) fn predicate_keys(
    suggestions: &[DetectionSuggestion],
    instance: &InstanceSnapshot,
    left_out: &LeftOutFacts,
) -> Vec<RefreshKey> {
    let mut seen = BTreeSet::new();
    suggestions
        .iter()
        .filter(|suggestion| {
            matches!(&suggestion.scope, ScopeSelector::Instance { instance_id }
                if *instance_id == instance.instance_id)
        })
        .filter(|suggestion| !left_out.covers(&instance.instance_id, &suggestion.fact_key))
        .filter_map(|suggestion| {
            let unknown_reason = suggestion_unknown_reason(suggestion)?;
            (super::is_realistic(&suggestion.fact_key, unknown_reason)
                && seen.insert(suggestion.fact_key.as_str()))
            .then(|| RefreshKey {
                fact_key: suggestion.fact_key.clone(),
                unknown_reason,
                rule_id: None,
            })
        })
        .collect()
}

/// The `unknown_reason` token a predicate's suggestion carries, read as the selection-policy
/// reason of the same spelling; `None` for a reason no reading answers (a dependency or an
/// outcome).
fn suggestion_unknown_reason(suggestion: &DetectionSuggestion) -> Option<UnknownReason> {
    [
        UnknownReason::FactMissing,
        UnknownReason::FactExpired,
        UnknownReason::FactStale,
        UnknownReason::FactLowConfidence,
        UnknownReason::FactNotScalar,
        UnknownReason::FieldMissing,
        UnknownReason::TypeMismatch,
    ]
    .into_iter()
    .find(|candidate| unknown_token(*candidate) == suggestion.reason)
}

/// Settles every affected candidate that no reader can serve (§3.7 row 2) and plans R_I on every
/// instance where one can: its work entry with `fact_refresh_requested` for each key it reads,
/// and, unless one of its own gates holds it back, its candidate for the allocation.
pub(super) fn plan(
    context: &PlanContext<'_>,
    affected: Vec<AffectedCandidate>,
    work: &mut Vec<TaskWork>,
    candidates: &mut Vec<PlacementCandidate>,
) -> PolicyEvaluationResult<Vec<RefreshPlan>> {
    let mut by_instance = BTreeMap::<String, Vec<AffectedCandidate>>::new();
    for candidate in affected {
        by_instance
            .entry(candidate.instance_id.clone())
            .or_default()
            .push(candidate);
    }
    let settings = &context.inputs.settings;
    let mut plans = Vec::new();
    for (instance_id, affected) in by_instance {
        // §3.4 step 1: only candidates past the closure's positions 1-2 raise demand. On a held
        // or paused instance (or one a blackout covers) a candidate the score stage deferred
        // carries the hold's reason alone, as the closure would have given it, and no reading is
        // requested while the hold lasts; the first round after it ends raises the demand.
        // Workflow #411 ruling 77 A (Alice 10-28): a predicate's carries the hold's reason too,
        // after its own `trigger_unknown` or `feedback_stop_unknown`, so its last reason says
        // what holds it instead of a bare undecided trigger; its detection suggestions name the
        // keys it waits for, and it takes the hold's wake.
        if let Some(hold) = context.inputs.instance_holds.get(&instance_id) {
            for candidate in &affected {
                let entry = &mut work[candidate.work_index];
                // A score-stage candidate passed its trigger and is deferred here; a predicate's
                // undecided trigger or feedback stop already settled its state.
                if !candidate.predicate {
                    entry.state = SchedulingDecisionState::Deferred;
                }
                entry.reasons.push(hold.reason.clone());
                entry.next_wake_unix_ms = min_wake(entry.next_wake_unix_ms, hold.next_wake_unix_ms);
            }
            continue;
        }
        let reader = context
            .inputs
            .readers
            .iter()
            .find(|reader| reader.instance_id == instance_id);
        let mut requested = BTreeMap::<&str, &RefreshKey>::new();
        let mut planned = Vec::new();
        let mut inherited: Option<&TaskRank> = None;
        for candidate in &affected {
            let entry = &mut work[candidate.work_index];
            entry.state = SchedulingDecisionState::Deferred;
            let mut read = Vec::new();
            for key in &candidate.keys {
                // §3.7 row 2: no reader can serve the key.
                let problem = match reader {
                    _ if !settings.enabled => Some(ReaderProblem::Disabled),
                    None => Some(ReaderProblem::PackageUnbound),
                    Some(reader) => reader.problem.or_else(|| {
                        (!reader.marked_keys.contains(&key.fact_key))
                            .then_some(ReaderProblem::KeyNotMarked)
                    }),
                };
                match problem {
                    Some(problem) => {
                        entry
                            .reasons
                            .push(unbound_reason(&instance_id, key, Some(problem)))
                    }
                    None => match reader.and_then(|reader| {
                        key_wait(context, reader, key).map(|until| (reader, until))
                    }) {
                        // #503 REFRESH-MISS rule 4 (the coordinator's rulings of 12-05, fix
                        // round 1): the key's own wait after runs that left it unknown holds it
                        // back. R_I is not requested for it before the wait's end: the candidate
                        // waits under `fact_refresh_unresolved` (a reading ran and the key is still
                        // unknown, §3.7 row 5) naming that end, and wakes at it; on an instance the
                        // idle action closed only a due candidate takes the wake (IDLE-1P), so the
                        // key alone never wakes a closed game.
                        Some((reader, until)) => {
                            entry.reasons.push(unresolved_reason(
                                &instance_id,
                                &reader.package_id,
                                key,
                                Some(until),
                            ));
                            let due = entry.eligibility == EligibilityState::True
                                && !candidate.held_not_positive;
                            if due || !context.inputs.idle_closed.contains_key(&instance_id) {
                                entry.next_wake_unix_ms =
                                    min_wake(entry.next_wake_unix_ms, Some(until));
                            }
                        }
                        None => {
                            requested.entry(key.fact_key.as_str()).or_insert(key);
                            read.push(key.clone());
                        }
                    },
                }
            }
            if !read.is_empty() {
                if inherited.is_none_or(|rank| rank.total_score < candidate.rank.total_score) {
                    inherited = Some(&candidate.rank);
                }
                planned.push((candidate.work_index, read));
            }
        }
        let (Some(reader), Some(inherited)) = (reader, inherited) else {
            continue;
        };
        let instance = context
            .facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "fact refresh instance '{instance_id}' is missing from the snapshot"
                ))
            })?;
        let state = context
            .task_states
            .get(&(FACT_REFRESH_TASK_ID, instance_id.as_str()))
            .copied();
        let failed =
            state.is_some_and(|state| state.terminal_state == Some(TaskTerminalState::Failed));
        let work_index = work.len();
        let mut entry = TaskWork::new(FACT_REFRESH_TASK_ID.to_owned(), instance_id.clone());
        entry.eligibility = EligibilityState::True;
        entry.state = SchedulingDecisionState::Eligible;
        for key in requested.values() {
            entry.reasons.push(requested_reason(&instance_id, key));
        }
        let keys = requested.keys().copied().collect::<Vec<_>>();
        // #455 RR3e fix round 1 (register §1.560, ruling 2): the planned candidates held as not
        // positive, which are not due.
        let not_due = affected
            .iter()
            .filter(|candidate| candidate.held_not_positive)
            .map(|candidate| candidate.work_index)
            .collect::<BTreeSet<_>>();
        // IDLE-1P (#405, review M-1): the idle hold is decided whatever R_I's own gates say, so
        // a minimum interval, a failure backoff or a limit keeps its reasons and its wake on R_I
        // alone and never becomes a wake of the candidates on a closed instance.
        let own = own_gate(context, instance, reader, state, &keys, &mut entry)?;
        let held = idle_gate(
            context.inputs,
            &instance_id,
            &planned,
            &not_due,
            work,
            &mut entry,
        );
        let idle_held = held.is_some();
        let gate = own.or(held);
        match gate {
            Some(gate) => {
                entry.state = SchedulingDecisionState::Deferred;
                let (RefreshGate::Limit { wake, .. } | RefreshGate::Temporary { wake, .. }) = gate;
                entry.next_wake_unix_ms = wake;
            }
            None => {
                let candidate = refresh_candidate(context, instance, state, inherited, work_index)?;
                entry.rank = Some(candidate.rank.clone());
                entry.record = Some(RankRecord {
                    base_total: candidate.rank.total_score,
                    stage: None,
                    resources: None,
                    promoted: false,
                    affinity: false,
                    tie_breaker: candidate.tie_breaker,
                    tie: candidate.tie.clone(),
                    chain_head: None,
                    benefit: None,
                });
                candidates.push(candidate);
            }
        }
        work.push(entry);
        plans.push(RefreshPlan {
            instance_id,
            package_id: reader.package_id.clone(),
            work_index,
            affected: planned,
            pre_gate: gate,
            state: state.cloned(),
            last_failure_code: reader.last_failure_code.filter(|_| failed),
            idle_held,
        });
    }
    Ok(plans)
}

/// R_I's own gates before the allocation (§3.4 step 3, §3.9 item 1), each with the reason its
/// decision carries: placement without an activity profile, the rest after failed runs in a row
/// (Workflow #490 FR-1, [`failure_rest_until`]) and the daily limit (limits); an unavailable
/// instance, a host that cannot take its load and the minimum interval or failure backoff (for
/// now).
fn own_gate(
    context: &PlanContext<'_>,
    instance: &InstanceSnapshot,
    reader: &FactRefreshReader,
    state: Option<&TaskRuntimeSnapshot>,
    keys: &[&str],
    entry: &mut TaskWork,
) -> PolicyEvaluationResult<Option<RefreshGate>> {
    let settings = &context.inputs.settings;
    let now = context.time.unix_ms;
    let Some(profile) = select_activity_profile(context.profiles, instance) else {
        entry.reasons.push(reason(
            PolicyCode::ActivityProfileMissing,
            format!(
                "instance '{}' has no matching activity profile",
                instance.instance_id
            ),
        ));
        return Ok(Some(RefreshGate::Limit {
            limit: RefreshLimit::Placement,
            gate: Some(PolicyCode::ActivityProfileMissing.code()),
            wake: None,
        }));
    };
    // The activity day the Runtime counts the daily limit in; outside every window the
    // admission preview reports the closed window.
    if let Some(window) = activity_window_at(profile, now)? {
        // Workflow #490 FR-1: the rest after failed runs in a row wakes at its own end; the daily
        // limit at the window's end.
        let limited = match failure_rest_until(context, profile, &window, instance, state)? {
            Some(until) => Some((RefreshLimit::FailurePause, until)),
            None if reader.dispatched_today >= settings.daily_limit => {
                Some((RefreshLimit::DailyLimit, window.until_unix_ms))
            }
            None => None,
        };
        if let Some((limit, until)) = limited {
            let wake = Some(until);
            for key in keys {
                entry.reasons.push(exhausted_reason(
                    &instance.instance_id,
                    key,
                    &reader.package_id,
                    limit,
                    None,
                    wake,
                ));
            }
            return Ok(Some(RefreshGate::Limit {
                limit,
                gate: None,
                wake,
            }));
        }
    }
    if !instance.available {
        entry.reasons.push(reason(
            PolicyCode::InstanceUnavailable,
            "the instance is unavailable",
        ));
        return Ok(Some(RefreshGate::Temporary {
            gate: Some(PolicyCode::InstanceUnavailable.code()),
            wake: None,
        }));
    }
    let host = context
        .hosts
        .get(instance.host_id.as_str())
        .ok_or_else(|| {
            PolicyEvaluationError::invalid(format!(
                "instance '{}' references missing host '{}'",
                instance.instance_id, instance.host_id
            ))
        })?;
    let load = ResourceLoad::new(
        &fact_refresh_task().load_profile,
        host.heavy_threshold_milli,
    );
    // Workflow #427-B: the package's own (light) load against the host's capacity.
    if !host.fits_capacity(load) {
        entry.reasons.push(reason(
            PolicyCode::HostCapacityInsufficient,
            format!(
                "host '{}' cannot satisfy the fact refresh load profile",
                instance.host_id
            ),
        ));
        return Ok(Some(RefreshGate::Temporary {
            gate: Some(PolicyCode::HostCapacityInsufficient.code()),
            wake: None,
        }));
    }
    if let Some(until) = next_eligible(settings, state)?
        && now < until
    {
        entry.reasons.push(reason(
            PolicyCode::TaskCooldownActive,
            format!(
                "the fact refresh waits for its minimum interval or failure backoff until {until}"
            ),
        ));
        return Ok(Some(RefreshGate::Temporary {
            gate: Some(PolicyCode::TaskCooldownActive.code()),
            wake: Some(until),
        }));
    }
    Ok(None)
}

/// IDLE-1P (#405): R_I on an instance the idle action closed. No candidate it unlocks is due
/// (each read its keys through an undecided predicate): R_I is held back with the instance's
/// [`IdleClosed`] reason, so the keys stay unknown until the instance's next natural wake. Past
/// R_I's own gates this is the gate (no wake) its candidates' `fact_refresh_pending` names; when
/// one of R_I's own gates holds it too (review M-1: its minimum interval, failure backoff or a
/// limit), that gate stays the one named and keeps its wake on R_I alone. Either way the plan is
/// idle-held: its candidates take no wake from R_I (`finish`). A due candidate (its trigger
/// true, its feedback stop false) needs the reading now: R_I goes on, and the idle check wakes
/// the instance for that candidate before R_I's dispatch is admitted. #455 RR3e fix round 1
/// (register §1.560, ruling 2): one the net-benefit gate held as not positive (`not_due`, by work
/// index) is not due: a reading alone never brings a closed game back for it.
fn idle_gate(
    inputs: &FactRefreshInputs,
    instance_id: &str,
    planned: &[(usize, Vec<RefreshKey>)],
    not_due: &BTreeSet<usize>,
    work: &[TaskWork],
    entry: &mut TaskWork,
) -> Option<RefreshGate> {
    let closed = inputs.idle_closed.get(instance_id)?;
    if planned.iter().any(|(work_index, _)| {
        work[*work_index].eligibility == EligibilityState::True && !not_due.contains(work_index)
    }) {
        return None;
    }
    entry.reasons.push(closed.reason.clone());
    Some(RefreshGate::Temporary {
        gate: Some(closed.gate),
        wake: None,
    })
}

/// When R_I may next be dispatched by its own clocks: the minimum interval after its latest
/// dispatch and, after a failed run, the failure backoff from the run's end.
fn next_eligible(
    settings: &FactRefreshSettings,
    state: Option<&TaskRuntimeSnapshot>,
) -> PolicyEvaluationResult<Option<u64>> {
    let Some(state) = state else {
        return Ok(None);
    };
    let overflow = || PolicyEvaluationError::overflow("fact refresh interval overflowed");
    let interval = state
        .last_dispatched_unix_ms
        .map(|at| {
            at.checked_add(settings.min_interval_ms)
                .ok_or_else(overflow)
        })
        .transpose()?;
    let backoff = if state.terminal_state == Some(TaskTerminalState::Failed) {
        state
            .completed_window
            .as_ref()
            .map(|completed| completed.completed_at_unix_ms)
            .or(state.last_dispatched_unix_ms)
            .map(|at| {
                at.checked_add(settings.failure_backoff_ms)
                    .ok_or_else(overflow)
            })
            .transpose()?
    } else {
        None
    };
    Ok(match (interval, backoff) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (one, other) => one.or(other),
    })
}

/// Workflow #490 FR-1 (`contracts/scheduling/README.md`, "Fact refresh", "Its own gates"): the end
/// of R_I's rest after failed runs in a row, while it lasts at the evaluation's instant. R_I rests
/// when its latest run failed, its failed runs in a row since its last success reach
/// `max_consecutive_failures` and its latest dispatch lies in the current activity day (`window`):
/// a failure of an earlier activity day rests nothing. With `k` the failures beyond the threshold
/// (0 at it), the rest lasts `failure_backoff_ms × 2^(k+1)`, at most [`FAILURE_REST_MAX_MS`],
/// counted from that latest dispatch (the snapshot's `last_dispatched_unix_ms`, the admission
/// instant of the pair's latest dispatch, the instant this gate reads for its latest run), and
/// never past `window`'s end; the arithmetic saturates, and a `failure_backoff_ms` of 0 gives no
/// rest. A scheduled run of another task on the instance dispatched after that latest dispatch that
/// succeeded ends the rest at once ([`succeeded_since`]); what holds R_I then is its minimum
/// interval and its failure backoff (`next_eligible`).
fn failure_rest_until(
    context: &PlanContext<'_>,
    profile: &ActivityProfile,
    window: &ActivityWindowOccurrence,
    instance: &InstanceSnapshot,
    state: Option<&TaskRuntimeSnapshot>,
) -> PolicyEvaluationResult<Option<u64>> {
    let settings = &context.inputs.settings;
    let Some(state) = state else {
        return Ok(None);
    };
    let (Some(TaskTerminalState::Failed), Some(streak), Some(failed_at)) = (
        state.terminal_state,
        state.failure_streak,
        state.last_dispatched_unix_ms,
    ) else {
        return Ok(None);
    };
    let Some(beyond) = u32::from(streak).checked_sub(settings.max_consecutive_failures) else {
        return Ok(None);
    };
    let same_day = activity_window_at(profile, failed_at)?
        .is_some_and(|run| run.local_day == window.local_day);
    if !same_day || succeeded_since(context.task_states, &instance.instance_id, failed_at) {
        return Ok(None);
    }
    let length = rest_length(settings.failure_backoff_ms, beyond);
    let until = failed_at.saturating_add(length).min(window.until_unix_ms);
    Ok((length > 0 && context.time.unix_ms < until).then_some(until))
}

/// Workflow #490 FR-1: how long R_I rests after failed runs in a row, `beyond` of them past the
/// threshold: `failure_backoff_ms × 2^(beyond+1)`, saturating, at most [`FAILURE_REST_MAX_MS`].
fn rest_length(failure_backoff_ms: u64, beyond: u32) -> u64 {
    let shift = beyond.saturating_add(1);
    let factor = 1_u64.checked_shl(shift).unwrap_or(u64::MAX);
    failure_backoff_ms
        .saturating_mul(factor)
        .min(FAILURE_REST_MAX_MS)
}

/// #503 REFRESH-MISS rules 1 to 3 and 6 (the coordinator's rulings of 12-05, fix round 1;
/// `contracts/scheduling/README.md`, "Fact refresh", "A key a reading left unknown"): when R_I
/// may next be requested for `key` on the reader's instance, while that lies after the
/// evaluation's instant. One of the reader's runs missed the key when it settled as a success,
/// its reason chain requested the key, it was dispatched at or after L (`None`: every run is one
/// of this Runtime's) and the instance holds no usable reading of the key since that dispatch:
/// the run left the key unknown (rule 1), in the sense of §3.7 row 5 ([`unresolved`]). A usable
/// reading is the instance's record of the key observed at or after the run's dispatch,
/// whichever run wrote it: no run before it counts, so the count starts again from none once the
/// key is read (rule 3), and a key that was read and has expired since is no miss (rule 6). A
/// record recognition could not make usable ([`unusable`]: the key is unknown for too little
/// confidence, not a scalar or another type) is no reading at all: every run since L that
/// requested the key counts. With `n` such runs (rule 2), the key may next be requested
/// `min_interval_ms × 2^(n−1)` after the end of the latest of them, at most
/// [`FAILURE_REST_MAX_MS`] ([`miss_wait_length`]). A failed or stopped run neither counts nor
/// ends the count: its rest and backoff are R_I's own gates (FR-1). A run dispatched before L
/// belongs to an earlier Runtime (rule 3: a restart starts the count again), and the host gives
/// no run admitted before the latest check that found the package files changed
/// ([`FactRefreshReader::runs`]). `None` when no run missed the key, or its wait has ended.
fn key_wait(
    context: &PlanContext<'_>,
    reader: &FactRefreshReader,
    key: &RefreshKey,
) -> Option<u64> {
    let fact_key = key.fact_key.as_str();
    let loaded_at = context.inputs.instance_facts_loaded_at_unix_ms;
    let read_at = instance_record(context.facts, &reader.instance_id, fact_key)
        .filter(|_| !unusable(key.unknown_reason))
        .map(|record| record.observed_at_unix_ms);
    let mut misses = 0_u32;
    let mut last_end = None::<u64>;
    for run in &reader.runs {
        let missed = run.succeeded
            && run.requested_keys.contains(fact_key)
            && loaded_at.is_none_or(|loaded_at| run.dispatched_at_unix_ms >= loaded_at)
            && read_at.is_none_or(|read_at| read_at < run.dispatched_at_unix_ms);
        if missed {
            misses = misses.saturating_add(1);
            last_end = last_end.max(Some(run.ended_at_unix_ms));
        }
    }
    let until = last_end?.saturating_add(miss_wait_length(
        context.inputs.settings.min_interval_ms,
        misses,
    ));
    (context.time.unix_ms < until).then_some(until)
}

/// #503 REFRESH-MISS rule 2: how long a key waits after `misses` (at least one) successful runs in
/// a row left it unknown: `min_interval_ms × 2^(misses−1)`, saturating, at most
/// [`FAILURE_REST_MAX_MS`]. With the shipped minimum interval 5, 10, 20, 40 and 80 minutes after
/// the first to the fifth miss and two hours from the sixth on; a minimum interval of 0 gives no
/// wait.
fn miss_wait_length(min_interval_ms: u64, misses: u32) -> u64 {
    let factor = 1_u64
        .checked_shl(misses.saturating_sub(1))
        .unwrap_or(u64::MAX);
    min_interval_ms
        .saturating_mul(factor)
        .min(FAILURE_REST_MAX_MS)
}

/// Workflow #490 FR-1 (the coordinator's ruling 2 on board #490): whether a scheduled run of
/// another task of the catalogue on `instance_id` was dispatched after `failed_at` and succeeded,
/// as the evaluation's task snapshots show it: the latest admitted dispatch of a pair of the
/// instance other than the fact refresh's own, later than `failed_at`, settled as a success. The
/// Runtime projects into these snapshots its scheduled dispatches alone (a direct run, a recovery
/// ladder's rung and its return-home run are none of them), each pair's latest; no other input is
/// read.
fn succeeded_since(
    task_states: &BTreeMap<(&str, &str), &TaskRuntimeSnapshot>,
    instance_id: &str,
    failed_at: u64,
) -> bool {
    task_states.values().any(|state| {
        state.instance_id == instance_id
            && state.task_id != FACT_REFRESH_TASK_ID
            && state.terminal_state == Some(TaskTerminalState::Succeeded)
            && state
                .last_dispatched_unix_ms
                .is_some_and(|dispatched_at| dispatched_at > failed_at)
    })
}

/// R_I's candidate for the allocation: the Runtime-owned task on the instance, with the rank of
/// the highest-ranked candidate it unlocks.
fn refresh_candidate(
    context: &PlanContext<'_>,
    instance: &InstanceSnapshot,
    state: Option<&TaskRuntimeSnapshot>,
    inherited: &TaskRank,
    work_index: usize,
) -> PolicyEvaluationResult<PlacementCandidate> {
    let task = fact_refresh_task();
    let profile = select_activity_profile(context.profiles, instance).ok_or_else(|| {
        PolicyEvaluationError::invalid(format!(
            "fact refresh instance '{}' lost its activity profile",
            instance.instance_id
        ))
    })?;
    let host = context
        .hosts
        .get(instance.host_id.as_str())
        .ok_or_else(|| {
            PolicyEvaluationError::invalid(format!(
                "instance '{}' references missing host '{}'",
                instance.instance_id, instance.host_id
            ))
        })?;
    Ok(PlacementCandidate {
        work_index,
        task_id: task.id.clone(),
        instance_id: instance.instance_id.clone(),
        host_id: instance.host_id.clone(),
        operation_id: task.entrypoint.operation_id.clone(),
        procedure_ref: task.procedure_ref.clone(),
        // SCH-M ED-2: the configured declared duration, unless the snapshot carries E.
        expected_duration_ms: snapshot_expected_runtime(task, state)
            .unwrap_or(context.inputs.settings.expected_duration_ms),
        yield_points: task.yield_points.clone(),
        load_profile: task.load_profile.clone(),
        load: ResourceLoad::new(&task.load_profile, host.heavy_threshold_milli),
        rank: inherited.clone(),
        affinity: false,
        promoted: false,
        value_milli: None,
        last_duration_ms: state.and_then(|state| state.last_duration_ms),
        expected_runtime_ms: snapshot_expected_runtime(task, state),
        tie_breaker: deterministic_tie_breaker(context.seed, &task.id, &instance.instance_id),
        // SS-2: no catalog declares the Runtime's own task: it has no measure and no condition,
        // and comes after every declared task in a tie.
        tie: TieKey::runtime_task(),
        chain_head: None,
        // SS-2b: the Runtime's own reading is readings maintenance (Alice's ruling 104 point 1):
        // of the maintenance tier, never judged by net benefit.
        business: false,
        judged: false,
        benefit: None,
        // SS-2d: never judged, so never within tolerance.
        zero_tier: false,
        // SS-2h: never judged, so never in a capped spending order.
        capped: None,
        facts_fresh_until_unix_ms: None,
        activity_profile_id: profile.id.clone(),
        daily_limit: task.daily_limit(),
        window_iteration_limit: task.window_iteration_limit(),
        max_runtime_ms: task.max_runtime_ms(),
    })
}

/// Gives every affected candidate its reason for each key R_I reads, by the first row of
/// model §3.7 that matches, and the earliest wake those rows name:
///
/// 3. R_I is selected this round: `fact_refresh_pending`, no wake;
/// 4. a limit holds R_I back: `fact_refresh_exhausted`, the limit's wake;
/// 5. R_I's latest dispatch since L settled successfully and still left the key unknown (no
///    record from it, or one it read with too little confidence or the wrong type):
///    `fact_refresh_unresolved`, R_I's next eligible time;
/// 6. anything else: `fact_refresh_pending` with the gate's code and wake, and the code of
///    R_I's latest failure when its latest run failed.
///
/// IDLE-1P (#405, review M-1): on an idle-held plan the rows keep their codes and gate, but no
/// wake of R_I's (its minimum interval, its failure backoff, a limit's end) reaches a candidate,
/// neither as its decision's wake nor as `next_eligible_unix_ms`: the candidate waits for the
/// instance's next natural wake, which the idle check plans from the instance's tasks, so a
/// reading alone never cold-starts a closed game.
///
/// #503 REFRESH-MISS: a key its own wait holds back ([`plan`], `key_wait`) is none of R_I's keys:
/// its reason was given when the round was planned.
pub(super) fn finish(
    plans: &[RefreshPlan],
    gates: &BTreeMap<usize, RefreshGate>,
    inputs: &FactRefreshInputs,
    facts: &EvaluationFacts,
    time: EvaluationTime,
    work: &mut [TaskWork],
) -> PolicyEvaluationResult<()> {
    for plan in plans {
        let selected = work[plan.work_index].state == SchedulingDecisionState::Selected;
        let gate = gates
            .get(&plan.work_index)
            .copied()
            .or(plan.pre_gate)
            .map(|gate| {
                if plan.idle_held {
                    gate.without_wake()
                } else {
                    gate
                }
            });
        let next_eligible = next_eligible(&inputs.settings, plan.state.as_ref())?
            .filter(|until| *until > time.unix_ms && !plan.idle_held);
        for (work_index, keys) in &plan.affected {
            let mut wake = None;
            for key in keys {
                let (reason, key_wake) = match gate {
                    _ if selected => (pending_reason(plan, key, None, None, None), None),
                    Some(RefreshGate::Limit { limit, gate, wake }) => (
                        exhausted_reason(
                            &plan.instance_id,
                            &key.fact_key,
                            &plan.package_id,
                            limit,
                            gate,
                            wake,
                        ),
                        wake,
                    ),
                    Some(RefreshGate::Temporary { gate, wake }) => {
                        if unresolved(plan, key, inputs, facts) {
                            let wake = wake.or(next_eligible);
                            (
                                unresolved_reason(&plan.instance_id, &plan.package_id, key, wake),
                                wake,
                            )
                        } else {
                            (
                                pending_reason(plan, key, gate, plan.last_failure_code, wake),
                                wake,
                            )
                        }
                    }
                    None => (
                        pending_reason(plan, key, None, plan.last_failure_code, None),
                        None,
                    ),
                };
                work[*work_index].reasons.push(reason);
                wake = min_wake(wake, key_wake);
            }
            let entry = &mut work[*work_index];
            entry.next_wake_unix_ms = min_wake(entry.next_wake_unix_ms, wake);
        }
    }
    Ok(())
}

/// §3.7 row 5: R_I's latest dispatch settled successfully at or after L, and the key is still
/// unknown because of it: no record of the key since that dispatch, or one taken since then
/// that recognition could not make usable (too little confidence, not a scalar, another type).
/// A record R_I wrote that merely expired is not this row: R_I reads it again.
fn unresolved(
    plan: &RefreshPlan,
    key: &RefreshKey,
    inputs: &FactRefreshInputs,
    facts: &EvaluationFacts,
) -> bool {
    let Some(state) = &plan.state else {
        return false;
    };
    let Some(dispatched_at) = state.last_dispatched_unix_ms else {
        return false;
    };
    if state.terminal_state != Some(TaskTerminalState::Succeeded)
        || inputs
            .instance_facts_loaded_at_unix_ms
            .is_some_and(|loaded_at| dispatched_at < loaded_at)
    {
        return false;
    }
    match instance_record(facts, &plan.instance_id, &key.fact_key) {
        None => true,
        Some(record) if record.observed_at_unix_ms < dispatched_at => true,
        Some(_) => unusable(key.unknown_reason),
    }
}

/// §3.7 row 5 (#503 REFRESH-MISS: and a key's misses, `key_wait`): whether a key unknown for
/// `unknown_reason` has a record recognition could not make usable (too little confidence, not a
/// scalar, another type), so the record is no reading of the key.
const fn unusable(unknown_reason: UnknownReason) -> bool {
    matches!(
        unknown_reason,
        UnknownReason::FactLowConfidence
            | UnknownReason::FactNotScalar
            | UnknownReason::TypeMismatch
    )
}

/// The instance's own record of `fact_key`, the only scope a reading writes (RR:158).
fn instance_record<'a>(
    facts: &'a EvaluationFacts,
    instance_id: &str,
    fact_key: &str,
) -> Option<&'a ObservedFact> {
    facts.facts.iter().find(|fact| {
        fact.fact_key == fact_key
            && matches!(&fact.scope, ScopeSelector::Instance { instance_id: scope }
                if scope == instance_id)
    })
}

/// `fact_refresh_unbound` (§3.7 row 2): no reader can refresh the key; `problem` says why when
/// the evaluation knows the readers (D2-S4), and is absent without them (D2-S1).
pub(super) fn unbound_reason(
    instance_id: &str,
    key: &RefreshKey,
    problem: Option<ReaderProblem>,
) -> DecisionReason {
    let outcome = Outcome::new(PolicyCode::FactRefreshUnbound)
        .instance_id(instance_id)
        .fact_key(key.fact_key.as_str())
        .unknown_reason(UnknownReasonToken(key.unknown_reason));
    let mut detail = format!(
        "instance_id={instance_id} fact_key={} unknown_reason={}",
        key.fact_key,
        unknown_token(key.unknown_reason)
    );
    let outcome = match problem {
        Some(problem) => {
            detail.push_str(&format!(" reader_problem={}", problem.as_str()));
            outcome.reader_problem(problem)
        }
        None => outcome,
    };
    reason_with(outcome, detail)
}

/// `fact_refresh_requested`: R_I is requested for the key (its decision and dispatch chain).
fn requested_reason(instance_id: &str, key: &RefreshKey) -> DecisionReason {
    let mut outcome = Outcome::new(PolicyCode::FactRefreshRequested)
        .instance_id(instance_id)
        .fact_key(key.fact_key.as_str())
        .unknown_reason(UnknownReasonToken(key.unknown_reason));
    let mut detail = format!(
        "instance_id={instance_id} fact_key={} unknown_reason={}",
        key.fact_key,
        unknown_token(key.unknown_reason)
    );
    if let Some(rule_id) = &key.rule_id {
        outcome = outcome.rule_id(rule_id.as_str());
        detail.push_str(&format!(" rule_id={rule_id}"));
    }
    reason_with(outcome, detail)
}

/// `fact_refresh_pending` (§3.7 rows 3 and 6).
fn pending_reason(
    plan: &RefreshPlan,
    key: &RefreshKey,
    gate: Option<Code>,
    failure: Option<Code>,
    wake: Option<u64>,
) -> DecisionReason {
    let mut outcome = Outcome::new(PolicyCode::FactRefreshPending)
        .instance_id(plan.instance_id.as_str())
        .fact_key(key.fact_key.as_str())
        .unknown_reason(UnknownReasonToken(key.unknown_reason))
        .package_id(plan.package_id.as_str());
    let mut detail = format!(
        "instance_id={} fact_key={} unknown_reason={} package_id={}",
        plan.instance_id,
        key.fact_key,
        unknown_token(key.unknown_reason),
        plan.package_id
    );
    if let Some(gate) = gate {
        outcome = outcome.gate_code(gate);
        detail.push_str(&format!(" gate_code={gate}"));
    }
    if let Some(failure) = failure {
        outcome = outcome.failure_code(failure);
        detail.push_str(&format!(" failure_code={failure}"));
    }
    if let Some(wake) = wake {
        outcome = outcome.next_eligible_unix_ms(wake);
        detail.push_str(&format!(" next_eligible_unix_ms={wake}"));
    }
    reason_with(outcome, detail)
}

/// `fact_refresh_unresolved` (§3.7 row 5; #503 REFRESH-MISS: and the key's own wait) of
/// `instance_id`'s reader `package_id`.
fn unresolved_reason(
    instance_id: &str,
    package_id: &str,
    key: &RefreshKey,
    wake: Option<u64>,
) -> DecisionReason {
    let mut outcome = Outcome::new(PolicyCode::FactRefreshUnresolved)
        .instance_id(instance_id)
        .fact_key(key.fact_key.as_str())
        .unknown_reason(UnknownReasonToken(key.unknown_reason))
        .package_id(package_id);
    let mut detail = format!(
        "instance_id={instance_id} fact_key={} unknown_reason={} package_id={package_id}",
        key.fact_key,
        unknown_token(key.unknown_reason),
    );
    if let Some(wake) = wake {
        outcome = outcome.next_eligible_unix_ms(wake);
        detail.push_str(&format!(" next_eligible_unix_ms={wake}"));
    }
    reason_with(outcome, detail)
}

/// `fact_refresh_exhausted` (§3.7 row 4).
fn exhausted_reason(
    instance_id: &str,
    fact_key: &str,
    package_id: &str,
    limit: RefreshLimit,
    gate: Option<Code>,
    wake: Option<u64>,
) -> DecisionReason {
    let mut outcome = Outcome::new(PolicyCode::FactRefreshExhausted)
        .instance_id(instance_id)
        .fact_key(fact_key)
        .package_id(package_id)
        .refresh_limit(limit);
    let mut detail = format!(
        "instance_id={instance_id} fact_key={fact_key} package_id={package_id} refresh_limit={}",
        limit.as_str()
    );
    if let Some(gate) = gate {
        outcome = outcome.gate_code(gate);
        detail.push_str(&format!(" gate_code={gate}"));
    }
    if let Some(wake) = wake {
        outcome = outcome.next_eligible_unix_ms(wake);
        detail.push_str(&format!(" next_eligible_unix_ms={wake}"));
    }
    reason_with(outcome, detail)
}
