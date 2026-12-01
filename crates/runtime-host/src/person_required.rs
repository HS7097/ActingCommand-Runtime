// SPDX-License-Identifier: AGPL-3.0-only

//! #479 PERSON (beside UPD-1, `application_update`; `contracts/package-reference.md`,
//! `interrupts.json` `result`): the instance fact `health.application.person_required` and the
//! scheduling hold it gives.
//!
//! - **The fact** (`contracts/instance-fact-store.md`, "Person required facts"): an
//!   instance-scoped text of the `health.` family that only the Runtime writes
//!   (`person_required_key_reserved` refuses it from a client): the page a run met, before the
//!   terminal of a run that a shared interrupt page with `result: person_required` ended; the
//!   empty text when a person's resume of the instance says the page is dealt with (fix round 1:
//!   `ResumeScheduling.person_dealt_with`; a resume without it, a tool's release of its own hold
//!   included, ends no wait). The record's observation is when the wait began. It never expires,
//!   carries no `invalidate_on` and is not seeded: a restart, a takeover and an emulator stop leave
//!   it as it is, and no time and no count end it.
//! - **The hold** (`contracts/scheduling-blackout.md`, "Order of the deferrals", the person's
//!   wait before position 4a): while an instance's fact names a page, every candidate of the
//!   instance, a store update package's task included, is deferred with `person_required_pending`
//!   and no wake of its own, whatever its rank ([`hold`], for a candidate the round settles before
//!   asking the eligibility closure); the fact refresh's deferral names it as its gate. The other
//!   members of the instance's device wait for it (`device_group_waiting`, `person_required`;
//!   `host/device_group.rs`). Fix round 1: the idle plan counts such a decision neither due nor a
//!   wake, as position 4a's ([`holds`]), and the host's gates treat the wait as a pause of the
//!   instance and of every other member of its device (`host/person_required.rs`): no ladder, no
//!   startup package, no automatic emulator start, no idle action or rest; relief alone may stop
//!   a waiting instance's emulator, which then stays stopped until a person's word.
//!
//! The Runtime names no game, application or page here.

use crate::codes::PersonRequiredCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_policy::{
    CandidateEligibility, DecisionReason, EvaluationFacts, FactValue, InstanceHolds, ScopeSelector,
    TaskDecision,
};
use std::collections::{BTreeMap, BTreeSet};

/// The fact's key: an instance-scoped key of the `health.` family only the Runtime writes (the
/// contract crate's, which the composer also reads).
pub(crate) const PERSON_REQUIRED_FACT_KEY: &str = actingcommand_contract::PERSON_REQUIRED_FACT_KEY;
/// The record's `source_detector`.
pub(crate) const PERSON_REQUIRED_DETECTOR: &str = "runtime.person-required";
/// The record's `schema_version`.
pub(crate) const PERSON_REQUIRED_SCHEMA: &str = "fact.v1";
/// The `source_snapshot_id` prefix of a run's write (`person_required:run:<run_id>`).
pub(crate) const PERSON_REQUIRED_RUN_PREFIX: &str = "person_required:run:";
/// The `source_snapshot_id` prefix of a person's release, a resume of the instance
/// (`person_required:resume:<request_id>`).
pub(crate) const PERSON_REQUIRED_RESUME_PREFIX: &str = "person_required:resume:";

/// One instance's wait for a person, as its fact holds it: the page its run met, and since when
/// (the record's observation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PersonWait {
    pub(crate) page_id: String,
    pub(crate) since_unix_ms: u64,
}

/// The page a value of the fact names: a text that is not empty. The empty text, another type or
/// a missing record name none.
pub(crate) fn waiting_page(value: &FactValue) -> Option<&str> {
    match value {
        FactValue::String(page_id) if !page_id.is_empty() => Some(page_id.as_str()),
        _ => None,
    }
}

/// The instances whose `health.application.person_required` names a page in `facts` (with a
/// confidence above zero), by alias, with the page and since when.
pub(crate) fn pending_instances(facts: &EvaluationFacts) -> BTreeMap<String, PersonWait> {
    facts
        .facts
        .iter()
        .filter(|fact| fact.fact_key == PERSON_REQUIRED_FACT_KEY && fact.confidence_milli > 0)
        .filter_map(|fact| {
            let page_id = waiting_page(&fact.value)?;
            match &fact.scope {
                ScopeSelector::Instance { instance_id } => Some((
                    instance_id.clone(),
                    PersonWait {
                        page_id: page_id.to_owned(),
                        since_unix_ms: fact.observed_at_unix_ms,
                    },
                )),
                ScopeSelector::Server { .. } | ScopeSelector::Game { .. } => None,
            }
        })
        .collect()
}

/// Fix round 1 (the coordinator's item 4, as UPD-1's `application_update::holds`): whether the
/// person's wait held `decision`: one of its reasons is `person_required_pending`, or names it as
/// its gate (a fact refresh's `fact_refresh_pending`). The idle plan counts such a decision neither
/// due nor as a wake, so no idle wake runs a startup package for it; the idle check leaves the
/// waiting instance alone as a paused one (`host/idle.rs`), so no action closes its screen.
pub(crate) fn holds(decision: &TaskDecision) -> bool {
    let code = PersonRequiredCode::Pending.as_str();
    decision.reasons.iter().any(|reason| {
        reason.outcome.code().as_str() == code
            || reason
                .outcome
                .value("gate_code")
                .and_then(serde_json::Value::as_str)
                == Some(code)
    })
}

/// The hold's reason for a candidate on the instance `instance_id` that waits as `wait` says.
fn reason(instance_id: &str, wait: &PersonWait) -> DecisionReason {
    DecisionReason {
        outcome: Outcome::new(PersonRequiredCode::Pending)
            .instance_id(instance_id)
            .fact_key(PERSON_REQUIRED_FACT_KEY)
            .page_id(wait.page_id.as_str())
            .observed_at_unix_ms(wait.since_unix_ms),
        detail: format!(
            "Runtime person required pending: instance_id={instance_id}; page_id={}",
            wait.page_id
        ),
    }
}

/// The hold as the evaluator's [`InstanceHolds`]: each waiting instance (`pending`) held with its
/// reason, no task exempt, so a candidate the round settles before it asks the eligibility closure
/// (behind its instance's selected candidate, the shared run limits or a chain handover) waits
/// with it too. It replaces a hold of position 4a or 4b of the same instance, which let the store
/// update tasks pass; a later position 2 hold (a switch cooldown) replaces it in turn.
pub(crate) fn hold(holds: &mut InstanceHolds, pending: &BTreeMap<String, PersonWait>) {
    for (instance_id, wait) in pending {
        holds.hold(
            instance_id.clone(),
            reason(instance_id, wait),
            PersonRequiredCode::Pending.code(),
            BTreeSet::new(),
        );
    }
}

/// The hold's deferral of a candidate on the instance `instance_id`: no wake of its own (a
/// person's resume changes the fact, which wakes the evaluation); a fact refresh's names the hold
/// as its gate.
pub(crate) fn deferral(
    instance_id: &str,
    wait: &PersonWait,
    fact_refresh: bool,
) -> CandidateEligibility {
    let reason = reason(instance_id, wait);
    if fact_refresh {
        CandidateEligibility::Refresh {
            reason,
            next_wake_unix_ms: None,
            gate: PersonRequiredCode::Pending.code(),
            limit: None,
        }
    } else {
        CandidateEligibility::Deferred {
            reason,
            next_wake_unix_ms: None,
        }
    }
}
