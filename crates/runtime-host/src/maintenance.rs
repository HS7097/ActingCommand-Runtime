// SPDX-License-Identifier: AGPL-3.0-only

//! MAINT-HOLD (beside UPD-1's `application_update` and #479 PERSON's `person_required`;
//! `contracts/package-reference.md`, `interrupts.json` `result`): the instance fact
//! `health.application.maintenance` and the deferral it gives.
//!
//! - **The fact** (`contracts/instance-fact-store.md`, "Maintenance facts"): an instance-scoped
//!   integer of the `health.` family that only the Runtime writes (`maintenance_key_reserved`
//!   refuses it from a client). Before the terminal of a run that a shared interrupt page with
//!   `result: maintenance` ended it is written one higher, so its value is how many such runs came
//!   in a row and its observation is when the latest one met the page; before the successful
//!   terminal of a run of the instance that is neither its startup package's nor a ladder rung's it
//!   is written 0 while it is above 0; a start seeds 0 for a configured instance that has no record.
//!   It never expires and carries no `invalidate_on`: a restart, a takeover and an emulator stop
//!   leave it as it is.
//! - **The deferral** (`contracts/scheduling-blackout.md`, "Order of the deferrals", after the
//!   person's wait and before position 4a): while the evaluation's time is before the fact's
//!   observation plus `scheduling.unavailable_probe`'s interval for its count, every candidate of
//!   the instance (a store update package's task, an owed rerun, an immediate rerun, a remedy
//!   request, the fact refresh included) waits with `maintenance_pending`, that time its wake
//!   ([`deferral`]); a candidate the round settles before it asks the eligibility closure waits
//!   with the same reason ([`hold`]). The time is computed from the fact at each evaluation and
//!   kept nowhere, so a restart keeps it and a changed interval takes effect at once. Nothing but
//!   that time ends it: the candidate dispatched once it has passed meets the game cold (the
//!   application of an instance that declares a startup package was stopped) and is the try; on an
//!   instance that declares none it meets what was left on screen.
//!
//! The Runtime names no game, application or page here.

use crate::codes::MaintenanceCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_policy::{
    CandidateEligibility, DecisionReason, EvaluationFacts, FactValue, InstanceHolds, ScopeSelector,
    TaskDecision,
};
use actingcommand_runtime_config::UnavailableProbeConfig;
use std::collections::{BTreeMap, BTreeSet};

/// The fact's key: an instance-scoped key of the `health.` family only the Runtime writes (the
/// contract crate's, which the composer also reads).
pub(crate) const MAINTENANCE_FACT_KEY: &str = actingcommand_contract::MAINTENANCE_FACT_KEY;
/// The record's `source_detector`.
pub(crate) const MAINTENANCE_DETECTOR: &str = "runtime.maintenance";
/// The record's `schema_version`.
pub(crate) const MAINTENANCE_SCHEMA: &str = "fact.v1";
/// The `source_snapshot_id` prefix of a run's write (`maintenance:run:<run_id>`).
pub(crate) const MAINTENANCE_RUN_PREFIX: &str = "maintenance:run:";
/// The `source_snapshot_id` of a start's seed.
pub(crate) const MAINTENANCE_SEED: &str = "maintenance:seed";
/// A start's seed's `observed_at_unix_ms`, the earliest time a fact record may carry, as UPD-1's
/// seed is dated: the seed states the default, not something the Runtime saw, so it never
/// post-dates an evaluation.
pub(crate) const MAINTENANCE_SEED_OBSERVED_AT_UNIX_MS: u64 = 1;

/// One instance's deferral, as its fact and the interval in effect give it: the runs in a row that
/// met a maintenance page, when the latest one met it, and the time the deferral ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MaintenanceHold {
    pub(crate) count: u32,
    pub(crate) observed_at_unix_ms: u64,
    pub(crate) until_unix_ms: u64,
}

/// The count a value of the fact holds: an integer above 0. 0, another type or a missing record
/// hold none.
pub(crate) fn count_of(value: &FactValue) -> Option<u32> {
    match value {
        FactValue::Integer(count) if *count > 0 => Some(u32::try_from(*count).unwrap_or(u32::MAX)),
        _ => None,
    }
}

/// When the deferral of the count `count`, observed at `observed_at_unix_ms`, ends: the
/// observation plus `probe`'s interval for that count (the first interval for the first, each
/// next one `factor` times longer, never above `max_interval_ms`).
pub(crate) fn deferral_end(
    count: u32,
    observed_at_unix_ms: u64,
    probe: &UnavailableProbeConfig,
) -> u64 {
    observed_at_unix_ms.saturating_add(probe.interval_ms(count))
}

/// The instances whose `health.application.maintenance` in `facts` (with a confidence above zero)
/// is above 0 and whose deferral has not ended at `now_unix_ms`, by alias, each with its
/// deferral.
pub(crate) fn pending_instances(
    facts: &EvaluationFacts,
    now_unix_ms: u64,
    probe: &UnavailableProbeConfig,
) -> BTreeMap<String, MaintenanceHold> {
    facts
        .facts
        .iter()
        .filter(|fact| fact.fact_key == MAINTENANCE_FACT_KEY && fact.confidence_milli > 0)
        .filter_map(|fact| {
            let count = count_of(&fact.value)?;
            let instance_id = match &fact.scope {
                ScopeSelector::Instance { instance_id } => instance_id.clone(),
                ScopeSelector::Server { .. } | ScopeSelector::Game { .. } => return None,
            };
            let until_unix_ms = deferral_end(count, fact.observed_at_unix_ms, probe);
            (now_unix_ms < until_unix_ms).then_some((
                instance_id,
                MaintenanceHold {
                    count,
                    observed_at_unix_ms: fact.observed_at_unix_ms,
                    until_unix_ms,
                },
            ))
        })
        .collect()
}

/// The deferral's reason for a candidate on the instance `instance_id` that `held` holds.
fn reason(instance_id: &str, held: &MaintenanceHold) -> DecisionReason {
    DecisionReason {
        outcome: Outcome::new(MaintenanceCode::Pending)
            .instance_id(instance_id)
            .fact_key(MAINTENANCE_FACT_KEY)
            .count(held.count)
            .observed_at_unix_ms(held.observed_at_unix_ms)
            .next_eligible_unix_ms(held.until_unix_ms),
        detail: format!(
            "Runtime maintenance pending: instance_id={instance_id}; count={}; next_eligible_unix_ms={}",
            held.count, held.until_unix_ms
        ),
    }
}

/// The deferral as the evaluator's [`InstanceHolds`]: each instance in `pending` held with its
/// reason, no task exempt, so a candidate the round settles before it asks the eligibility closure
/// (behind its instance's selected candidate, the shared run limits or a chain handover) waits with
/// it too. It replaces a hold of position 4a or 4b of the same instance; a later person's wait or
/// position 2 hold (a switch cooldown) replaces it in turn. Such a candidate names no wake of its
/// own: another candidate of the instance, asked of the closure, carries the deferral's end.
pub(crate) fn hold(holds: &mut InstanceHolds, pending: &BTreeMap<String, MaintenanceHold>) {
    for (instance_id, held) in pending {
        holds.hold(
            instance_id.clone(),
            reason(instance_id, held),
            MaintenanceCode::Pending.code(),
            BTreeSet::new(),
        );
    }
}

/// The deferral of a candidate on the instance `instance_id` that `held` holds: its end is the
/// candidate's wake; a fact refresh's names the deferral as its gate.
pub(crate) fn deferral(
    instance_id: &str,
    held: &MaintenanceHold,
    fact_refresh: bool,
) -> CandidateEligibility {
    let reason = reason(instance_id, held);
    if fact_refresh {
        CandidateEligibility::Refresh {
            reason,
            next_wake_unix_ms: Some(held.until_unix_ms),
            gate: MaintenanceCode::Pending.code(),
            limit: None,
        }
    } else {
        CandidateEligibility::Deferred {
            reason,
            next_wake_unix_ms: Some(held.until_unix_ms),
        }
    }
}

/// Whether the deferral held `decision`, and until when, for the idle plan: `None` when none of its
/// reasons is `maintenance_pending` or names it as its gate (a fact refresh's
/// `fact_refresh_pending`); else the latest end such a reason names (`next_eligible_unix_ms`), or
/// the decision's own wake when none names one. The idle plan counts such a decision due at that
/// end, as a candidate a blackout or a closed activity window holds back, never before.
pub(crate) fn held_until(decision: &TaskDecision) -> Option<Option<u64>> {
    let code = MaintenanceCode::Pending.as_str();
    let mut held = false;
    let mut until = None;
    for reason in &decision.reasons {
        if reason.outcome.code().as_str() == code {
            held = true;
            until = until.max(
                reason
                    .outcome
                    .value("next_eligible_unix_ms")
                    .and_then(serde_json::Value::as_u64),
            );
        } else if reason
            .outcome
            .value("gate_code")
            .and_then(serde_json::Value::as_str)
            == Some(code)
        {
            held = true;
        }
    }
    held.then_some(until.or(decision.next_wake_unix_ms))
}
