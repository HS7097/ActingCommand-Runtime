// SPDX-License-Identifier: AGPL-3.0-only

//! Idle plan first slice (0.12.181; the coordinator's ruling of 12-20; `contracts/runtime-config.md`,
//! "What wakes an idle instance"), the plan's half, on the explanation table as the policy host
//! records it. On an instance whose idle action can put it to sleep or whose plan a rest is decided
//! by (one set for the plan), a decision its cooldown defers wakes the plan at the cooldown's end,
//! whatever earlier time its own wake names (a regenerating pool's next step, which ruling 7 drops,
//! or a short clock's next occurrence), and a cooldown's end that equals a pool's step is kept. On
//! every other instance the plan is the one the decision's own wake gives, as before. Nothing reads
//! a clock.

use crate::application_update::IdleUpdateHold;
use crate::idle_action::IdlePlan;
use crate::schedule_explanation::{
    IdleGates, IdleHeldAhead, IdleHeldBack, IdleSleepers, ScheduleExplanationTable,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_policy::{
    DecisionReason, EligibilityState, PolicyCode, PolicyEvaluation, SchedulingDecisionState,
    TaskDecision,
};
use std::collections::BTreeSet;

const NODE: &str = "node-a";
const MINUTE_MS: u64 = 60_000;
/// The evaluation's time.
const AT: u64 = 1_799_971_200_000;
/// A regenerating pool's next projection step, two minutes ahead.
const STEP: u64 = AT + 2 * MINUTE_MS;
/// A short clock's next occurrence, a minute ahead.
const TICK: u64 = AT + MINUTE_MS;
/// The cooldown's end, two hours ahead.
const COOLDOWN_END: u64 = AT + 120 * MINUTE_MS;

/// The cooling task's decision: eligible, deferred by its cooldown, its own wake `wake` (the earlier
/// of its trigger's next time and the cooldown's end, as the evaluator gives it), carrying
/// `cooldown_until` beside it.
fn cooling(wake: u64, cooldown_until: Option<u64>) -> TaskDecision {
    TaskDecision {
        task_id: "task.cooling".to_owned(),
        instance_id: Some(NODE.to_owned()),
        eligibility: EligibilityState::True,
        state: SchedulingDecisionState::Deferred,
        rank: None,
        detection_suggestions: Vec::new(),
        reasons: vec![DecisionReason {
            outcome: Outcome::new(PolicyCode::TaskCooldownActive),
            detail: "fixture: task_cooldown_active".to_owned(),
        }],
        next_wake_unix_ms: Some(wake),
        cooldown_until_unix_ms: cooldown_until,
    }
}

/// The instance's plan from an evaluation of `decisions` at `AT`. With `pool_steps` the instance is
/// one whose idle action can put it to sleep (or whose plan a rest is decided by: the same set) and
/// those are the next projection steps of the regenerating pools the evaluation read; without, it
/// is any other instance.
fn plan_of(decisions: Vec<TaskDecision>, pool_steps: Option<&BTreeSet<u64>>) -> IdlePlan {
    let none = BTreeSet::new();
    let instances = if pool_steps.is_some() {
        BTreeSet::from([NODE.to_owned()])
    } else {
        BTreeSet::new()
    };
    let mut table = ScheduleExplanationTable::default();
    table.record_stopping(
        &PolicyEvaluation {
            decisions,
            next_wake_unix_ms: None,
            preload_hint: None,
            dispatch_intents: Vec::new(),
            reason_chains: Vec::new(),
        },
        "sha256:idle-cool",
        AT,
        &|_: &str, _: &str| -> Option<(u64, String)> { None },
        IdleGates {
            held_back: &IdleHeldBack::new(),
            held_ahead: &IdleHeldAhead::new(),
            update_hold: IdleUpdateHold::default(),
        },
        IdleSleepers {
            instances: &instances,
            pool_steps: pool_steps.unwrap_or(&none),
        },
    );
    table.idle_plan(NODE).expect("an evaluated plan")
}

// On a sleeper or a rester: the cooldown's end is the plan's wake, whether the decision's own wake
// is a pool's step or a short clock's occurrence; a cooldown's end on a pool's step stays. A decision
// that carries no cooldown's end reads as before: ruling 7 drops its pool's step.
#[test]
fn cool_p1_a_sleeper_or_rester_wakes_at_the_cooldowns_end() {
    let steps = BTreeSet::from([STEP]);
    let plan = plan_of(vec![cooling(STEP, Some(COOLDOWN_END))], Some(&steps));
    assert!(!plan.due_now, "{plan:?}");
    assert_eq!(
        plan.next_wake_unix_ms,
        Some(COOLDOWN_END),
        "the cooldown's end, not dropped with the pool's step: {plan:?}"
    );

    let plan = plan_of(vec![cooling(TICK, Some(COOLDOWN_END))], Some(&steps));
    assert!(!plan.due_now, "{plan:?}");
    assert_eq!(
        plan.next_wake_unix_ms,
        Some(COOLDOWN_END),
        "the cooldown's end, not the clock's next occurrence: {plan:?}"
    );

    let on_step = BTreeSet::from([COOLDOWN_END]);
    let plan = plan_of(
        vec![cooling(COOLDOWN_END, Some(COOLDOWN_END))],
        Some(&on_step),
    );
    assert_eq!(
        plan.next_wake_unix_ms,
        Some(COOLDOWN_END),
        "a time named stays, whichever pool's step it equals: {plan:?}"
    );

    let plan = plan_of(vec![cooling(STEP, None)], Some(&steps));
    assert_eq!(plan.next_wake_unix_ms, None, "ruling 7 as before: {plan:?}");
}

// On any other instance the cooldown's end changes nothing: the plan is the one the decision's own
// wake gives, the earlier time, as before.
#[test]
fn cool_p2_another_instance_plans_from_the_decisions_own_wake_as_before() {
    for wake in [STEP, TICK] {
        let carried = plan_of(vec![cooling(wake, Some(COOLDOWN_END))], None);
        assert_eq!(
            carried,
            plan_of(vec![cooling(wake, None)], None),
            "the plan of the same decision without the cooldown's end"
        );
        assert!(!carried.due_now, "{carried:?}");
        assert_eq!(carried.next_wake_unix_ms, Some(wake), "{carried:?}");
    }
}
