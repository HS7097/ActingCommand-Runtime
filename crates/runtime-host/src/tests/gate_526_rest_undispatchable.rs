// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest undispatchable (0.12.188; the coordinator's ruling of 12-26;
//! `contracts/runtime-config.md`, "The `idle` section"; `contracts/device-group.md`, "Device-level
//! actions", row 3): the rest of a device group of several does not read the plan of another member
//! on which the latest evaluation could dispatch nothing whatever the task, and the record of a
//! withheld rest names why the task or the reading due was not dispatched (`gate_code`). The
//! device group A and B of `gate_526_a3a` (two handset members under `return_home`, A in front),
//! the scheduler's latest plans a schedule explanation the test records from decisions as the
//! evaluator gives them, read by the check and again on the rest's key; no plan is given to the
//! check.
//!
//! - The table: which reasons hold the whole instance, and which do not; a selected task or a due
//!   store update task, which passes the entry block; the codes the plan's due task and its reading
//!   wait with (p1).
//! - Through the host: B's instance unavailable with a task due and a clock task near: A rests, its
//!   next due time its own (h1); B unavailable with its reading alone due: A rests (h2); B blocked
//!   at its entry, a task and its reading due: A rests (h3); B available with a task or its reading
//!   really due, or a task selected: nothing, and one record naming B, the word and the code that
//!   work waits with, none for the selected one (h4); A itself unavailable or blocked at its entry
//!   with a task due: nothing, and the record names A and its code (h5); B unavailable at the check
//!   and available again with a task due on the rest's key: the rest is given up there (h6).
//!
//! The same on a real evaluation, an unavailable member's task due: `gate_526_rest`'s u1. The lease
//! sweep's own idle check is spent before the plans are put in place, so the test's checks are the
//! only ones. Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds
//! a broken run. Nothing reads a clock; nothing names a device.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head};
use super::gate_373_nav3a::RETURN_HOME;
use super::gate_526_a3a::{A, B, Device, NOW_UNIX_MS, both_resting_a_in_front};
use super::gate_idle2_auto_host::{admitted, idle_outcomes};
use super::instance_workers::{all_events, phases};
use super::*;
use crate::application_update::IdleUpdateHold;
use crate::codes::{HostCode, IdleCode, IdleHold};
use crate::schedule_explanation::{
    IdleGates, IdleHeldAhead, IdleHeldBack, IdleNotRun, IdleSleepers, ScheduleExplanationTable,
};
use actingcommand_contract::RuntimeLifecyclePhase;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_policy::{
    DecisionReason, EligibilityState, FACT_REFRESH_TASK_ID, PolicyCode, PolicyEvaluation,
    SchedulingDecisionState, TaskDecision,
};
use serde_json::Value;

const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// Neutral task ids. Workflow #526 rest quiet: shared with `gate_526_rest_quiet`, as are the
/// decisions, the latest plans and the records read below (`pub(super)`).
pub(super) const TASK_A: &str = "neutral.task.a";
pub(super) const TASK_B: &str = "neutral.task.b";
const OTHER_TASK_B: &str = "neutral.task.b.other";
const STORE_TASK_B: &str = "neutral.task.b.store";

// ---- The scheduler's latest plans.

/// One decision of `alias`'s task `task_id` whose last reason is `code`, with its own wake `wake`.
pub(super) fn decision(
    alias: &str,
    task_id: &str,
    state: SchedulingDecisionState,
    eligibility: EligibilityState,
    code: Code,
    wake: Option<u64>,
) -> TaskDecision {
    TaskDecision {
        task_id: task_id.to_owned(),
        instance_id: Some(alias.to_owned()),
        eligibility,
        state,
        rank: None,
        detection_suggestions: Vec::new(),
        reasons: vec![DecisionReason {
            outcome: Outcome::new(code),
            detail: code.as_str().to_owned(),
        }],
        next_wake_unix_ms: wake,
        cooldown_until_unix_ms: None,
    }
}

/// `alias`'s task `task_id` past its trigger, which the placement blocked with `code`; `wake`, its
/// trigger's next time (none: triggered by a condition alone).
fn blocked(alias: &str, task_id: &str, code: Code, wake: Option<u64>) -> TaskDecision {
    decision(
        alias,
        task_id,
        SchedulingDecisionState::Blocked,
        EligibilityState::True,
        code,
        wake,
    )
}

/// `alias`'s candidate `task_id` deferred with `code` and no wake of its own.
pub(super) fn waiting(alias: &str, task_id: &str, code: Code) -> TaskDecision {
    decision(
        alias,
        task_id,
        SchedulingDecisionState::Deferred,
        EligibilityState::True,
        code,
        None,
    )
}

/// `alias`'s task `task_id` selected.
pub(super) fn selected(alias: &str, task_id: &str) -> TaskDecision {
    decision(
        alias,
        task_id,
        SchedulingDecisionState::Selected,
        EligibilityState::True,
        PolicyCode::RankAssigned.code(),
        None,
    )
}

/// A's one task, its trigger's next time a day after `at`: A may rest.
pub(super) fn a_far(at: u64) -> TaskDecision {
    decision(
        A,
        TASK_A,
        SchedulingDecisionState::Blocked,
        EligibilityState::False,
        PolicyCode::TriggerFalse.code(),
        Some(at + DAY_MS),
    )
}

/// The scheduler's latest plans after an evaluation at `at` that decided `decisions`, each plan
/// read as one a rest is decided by, [`STORE_TASK_B`] the one store update task.
pub(super) fn latest(at: u64, decisions: Vec<TaskDecision>) -> ScheduleExplanationTable {
    let mut table = ScheduleExplanationTable::default();
    let store_tasks = BTreeSet::from([STORE_TASK_B.to_owned()]);
    let none = BTreeSet::new();
    table.record_stopping(
        &PolicyEvaluation {
            decisions,
            next_wake_unix_ms: None,
            preload_hint: None,
            dispatch_intents: Vec::new(),
            reason_chains: Vec::new(),
        },
        "sha256:rest-undispatchable",
        at,
        &|_: &str, _: &str| -> Option<(u64, String)> { None },
        IdleGates {
            held_back: &IdleHeldBack::new(),
            held_ahead: &IdleHeldAhead::new(),
            update_hold: IdleUpdateHold {
                pending: &none,
                store_tasks: &store_tasks,
            },
        },
        IdleSleepers {
            instances: &BTreeSet::from([A.to_owned(), B.to_owned()]),
            pool_steps: &BTreeSet::new(),
        },
    );
    table
}

/// Why an evaluation that decided `decisions` dispatched no work of B.
fn b_not_run(decisions: Vec<TaskDecision>) -> IdleNotRun {
    latest(NOW_UNIX_MS, decisions).idle_not_run(B)
}

// p1: B held whole by each of the three reasons that hold an instance whatever the task, its task
// and its reading waiting with it; a reason of one task, a wait another run ends and a trigger not
// come hold nothing whole; a selected task or reading beside such a reason means B can run
// something; under the entry block alone a store update task due does, one cooling down does not;
// before any evaluation, and on an instance it decided nothing for, nothing is said.
#[test]
fn undispatchable_p1_only_a_reason_that_holds_the_whole_instance_counts() {
    let unavailable = PolicyCode::InstanceUnavailable.code();
    let entry_blocked = HostCode::InstanceEntryBlocked.code();
    for code in [
        unavailable,
        PolicyCode::ActivityProfileMissing.code(),
        entry_blocked,
    ] {
        assert_eq!(
            b_not_run(vec![
                a_far(NOW_UNIX_MS),
                waiting(B, FACT_REFRESH_TASK_ID, code),
                waiting(B, TASK_B, code),
            ]),
            IdleNotRun {
                selected: false,
                undispatchable: true,
                task_gate: Some(code),
                reading_gate: Some(code),
            },
            "{code}"
        );
    }
    for code in [
        PolicyCode::CapabilityMissing.code(),
        PolicyCode::InstanceOverrideDisabled.code(),
        PolicyCode::HostCapacityInsufficient.code(),
        PolicyCode::DeviceGroupWaiting.code(),
        PolicyCode::PolicyConcurrentRunsDeferred.code(),
    ] {
        assert_eq!(
            b_not_run(vec![waiting(B, TASK_B, code)]),
            IdleNotRun {
                selected: false,
                undispatchable: false,
                task_gate: Some(code),
                reading_gate: None,
            },
            "{code}"
        );
    }
    assert_eq!(
        b_not_run(vec![decision(
            B,
            TASK_B,
            SchedulingDecisionState::Blocked,
            EligibilityState::False,
            PolicyCode::TriggerFalse.code(),
            Some(NOW_UNIX_MS + DAY_MS),
        )]),
        IdleNotRun::default(),
        "no task due"
    );
    for run in [TASK_B, FACT_REFRESH_TASK_ID] {
        assert!(
            !b_not_run(vec![
                selected(B, run),
                blocked(B, OTHER_TASK_B, entry_blocked, None),
            ])
            .undispatchable,
            "{run} selected"
        );
    }
    let store_due = waiting(B, STORE_TASK_B, PolicyCode::DeviceGroupWaiting.code());
    let store_cooling = TaskDecision {
        next_wake_unix_ms: Some(NOW_UNIX_MS + MINUTE_MS),
        ..waiting(B, STORE_TASK_B, PolicyCode::TaskCooldownActive.code())
    };
    for (store, passes) in [(store_due, true), (store_cooling, false)] {
        assert_eq!(
            b_not_run(vec![waiting(B, TASK_B, entry_blocked), store.clone()]).undispatchable,
            !passes,
            "the entry block beside {store:?}"
        );
    }
    assert_eq!(
        ScheduleExplanationTable::default().idle_not_run(B),
        IdleNotRun::default(),
        "before any evaluation"
    );
    assert_eq!(
        b_not_run(vec![a_far(NOW_UNIX_MS)]),
        IdleNotRun::default(),
        "nothing decided for B"
    );
}

// ---- The host.

/// The group with both members under `return_home`, the device sampled, A in front, the lease
/// sweep's idle check spent and the scheduler's latest plans `table`'s.
pub(super) fn group_on(table: ScheduleExplanationTable) -> Device {
    let device = both_resting_a_in_front(&[]);
    device
        .host
        .spend_idle_sweep_for_test()
        .expect("the sweep's idle check spent");
    device
        .host
        .replace_schedule_explanation_for_test(table)
        .expect("the scheduler's latest plans");
    device
}

/// One idle check at `at` on the scheduler's latest plans, both members' policy identity the
/// neutral game and server.
pub(super) fn check(device: &Device, at: u64) {
    device.clock.set_unix_ms(at);
    let identity = || ("neutral".to_owned(), "test".to_owned());
    device
        .host
        .check_idle_instances_on_latest_plans_for_test(Some(&BTreeMap::from([
            (A.to_owned(), identity()),
            (B.to_owned(), identity()),
        ])))
        .expect("the idle check");
}

/// One `instance_idle_rest_withheld` as the ledger holds it: the instance it is recorded under and
/// its `idle_hold`, `idle_hold_alias`, `task_id` and `gate_code`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Told {
    pub(super) instance: Option<InstanceId>,
    pub(super) hold: Option<String>,
    pub(super) member: Option<String>,
    pub(super) task_id: Option<String>,
    pub(super) gate: Option<String>,
}

impl Told {
    /// The record under A of a rest withheld by `hold` of `member`'s plan.
    pub(super) fn under_a(
        device: &Device,
        hold: IdleHold,
        member: &str,
        task_id: Option<&str>,
        gate: Option<Code>,
    ) -> Self {
        Self {
            instance: Some(device.ids[A]),
            hold: Some(hold.as_str().to_owned()),
            member: Some(member.to_owned()),
            task_id: task_id.map(str::to_owned),
            gate: gate.map(|gate| gate.as_str().to_owned()),
        }
    }
}

/// Every `instance_idle_rest_withheld` after `after`, in ledger order.
pub(super) fn told(host: &RuntimeHost, after: u64) -> Vec<Told> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter(|(event, _)| event.sequence() > after)
        .filter_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(IdleCode::RestWithheld) =>
            {
                let text = |key: &str| {
                    outcome
                        .value(key)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                Some(Told {
                    instance: event.links().instance_id().copied(),
                    hold: text("idle_hold"),
                    member: text("idle_hold_alias"),
                    task_id: text("task_id"),
                    gate: text("gate_code"),
                })
            }
            _ => None,
        })
        .collect()
}

/// With the scheduler's latest plans `b`'s for B and a day to A's next task: A rests once, its next
/// due time its own, and nothing is recorded as withheld; nothing on B.
fn assert_a_rests_beside(b: Vec<TaskDecision>) {
    let mut decisions = vec![a_far(NOW_UNIX_MS)];
    decisions.extend(b);
    let device = group_on(latest(NOW_UNIX_MS, decisions));
    let before = head(&device.host);
    check(&device, NOW_UNIX_MS);
    device.assert_a_rested_once(before);
    assert_eq!(
        device.next_due(A, before),
        [Some(NOW_UNIX_MS + DAY_MS)],
        "A's own next due time"
    );
    assert!(told(&device.host, before).is_empty(), "nothing withheld");
    device.close();
}

/// With the scheduler's latest plans `decisions`: two checks, the second once the device has been
/// free for the threshold, take nothing and send nothing, and record one rest withheld under A by
/// `hold` of `member`'s plan, the task `task_id` due and the code `gate` that work waits with.
fn assert_withheld_by(
    decisions: Vec<TaskDecision>,
    hold: IdleHold,
    member: &str,
    task_id: Option<&str>,
    gate: Option<Code>,
) {
    let device = group_on(latest(NOW_UNIX_MS, decisions));
    let before = head(&device.host);
    check(&device, NOW_UNIX_MS);
    check(&device, NOW_UNIX_MS + HOME_MS);
    device.assert_nothing_taken(before);
    assert_eq!(
        told(&device.host, before),
        [Told::under_a(&device, hold, member, task_id, gate)]
    );
    device.close();
}

// h1: B's instance unavailable, a task of B triggered by a condition due (no time to let it
// through) and another whose clock comes again in five minutes, below the rest's threshold: A rests
// once, on the check and on its key, its record naming A's own next due time.
#[test]
fn undispatchable_h1_an_unavailable_members_tasks_keep_the_device_from_resting_no_more() {
    let unavailable = PolicyCode::InstanceUnavailable.code();
    let b = vec![
        blocked(B, TASK_B, unavailable, None),
        blocked(
            B,
            OTHER_TASK_B,
            unavailable,
            Some(NOW_UNIX_MS + 5 * MINUTE_MS),
        ),
    ];
    let plan = latest(NOW_UNIX_MS, b.clone())
        .idle_plan(B)
        .expect("B's latest plan");
    assert!(
        plan.due_now && plan.next_wake_unix_ms == Some(NOW_UNIX_MS + 5 * MINUTE_MS),
        "B's plan counts both: {plan:?}"
    );
    assert_a_rests_beside(b);
}

// h2: B's instance unavailable, none of its tasks past its trigger (one undecided) and its
// fact-refresh reading alone due: A rests once.
#[test]
fn undispatchable_h2_an_unavailable_members_reading_keeps_the_device_from_resting_no_more() {
    let b = vec![
        waiting(
            B,
            FACT_REFRESH_TASK_ID,
            PolicyCode::InstanceUnavailable.code(),
        ),
        decision(
            B,
            TASK_B,
            SchedulingDecisionState::Deferred,
            EligibilityState::Unknown,
            PolicyCode::FactRefreshPending.code(),
            None,
        ),
    ];
    let plan = latest(NOW_UNIX_MS, b.clone())
        .idle_plan(B)
        .expect("B's latest plan");
    assert!(
        !plan.due_now && plan.reading_due_unix_ms == Some(NOW_UNIX_MS),
        "B's reading alone is due: {plan:?}"
    );
    assert_a_rests_beside(b);
}

// h3: B blocked at its entry (position 4b), a task of B and its reading waiting with that block and
// no time: A rests once.
#[test]
fn undispatchable_h3_a_member_blocked_at_its_entry_keeps_the_device_from_resting_no_more() {
    let entry_blocked = HostCode::InstanceEntryBlocked.code();
    let b = vec![
        waiting(B, FACT_REFRESH_TASK_ID, entry_blocked),
        waiting(B, TASK_B, entry_blocked),
    ];
    let plan = latest(NOW_UNIX_MS, b.clone())
        .idle_plan(B)
        .expect("B's latest plan");
    assert!(plan.due_now, "B's plan counts the task due: {plan:?}");
    assert_a_rests_beside(b);
}

// h4: B available: a task of B waits for the device, B's reading for the host, or a task of B is
// selected: no rest is taken, and once the device has been free for the threshold one record under A
// names B, the word, the task due and the code that work waits with; none for the selected one,
// which waits for nothing.
#[test]
fn undispatchable_h4_an_available_members_work_due_keeps_the_device_and_the_record_says_why() {
    let group_waiting = PolicyCode::DeviceGroupWaiting.code();
    assert_withheld_by(
        vec![a_far(NOW_UNIX_MS), waiting(B, TASK_B, group_waiting)],
        IdleHold::TaskDue,
        B,
        Some(TASK_B),
        Some(group_waiting),
    );
    let capacity = PolicyCode::HostCapacityInsufficient.code();
    assert_withheld_by(
        vec![
            a_far(NOW_UNIX_MS),
            waiting(B, FACT_REFRESH_TASK_ID, capacity),
        ],
        IdleHold::ReadingDue,
        B,
        None,
        Some(capacity),
    );
    assert_withheld_by(
        vec![a_far(NOW_UNIX_MS), selected(B, TASK_B)],
        IdleHold::TaskDue,
        B,
        Some(TASK_B),
        None,
    );
}

// h5: A, in front, itself unavailable, then itself blocked at its entry, a task of its own due and
// B with nothing to do: its own plan is read as before, so nothing rests, and the record names A,
// its task and the code.
#[test]
fn undispatchable_h5_the_member_in_front_held_itself_does_not_rest() {
    for (code, own) in [
        (
            PolicyCode::InstanceUnavailable.code(),
            blocked(A, TASK_A, PolicyCode::InstanceUnavailable.code(), None),
        ),
        (
            HostCode::InstanceEntryBlocked.code(),
            waiting(A, TASK_A, HostCode::InstanceEntryBlocked.code()),
        ),
    ] {
        assert!(
            latest(NOW_UNIX_MS, vec![own.clone()])
                .idle_not_run(A)
                .undispatchable,
            "{code}: A held whole"
        );
        assert_withheld_by(vec![own], IdleHold::TaskDue, A, Some(TASK_A), Some(code));
    }
}

// h6: B unavailable at the check, so A's rest is asked for; on its key the latest evaluation finds B
// available again with a task due, waiting for the device: the rest is given up there, as for a
// pause that came meanwhile; nothing runs, is recorded or sent, A's stretch goes on, nothing on B.
#[test]
fn undispatchable_h6_a_member_available_again_on_the_rests_key_gives_the_rest_up() {
    let device = group_on(latest(
        NOW_UNIX_MS,
        vec![
            a_far(NOW_UNIX_MS),
            blocked(B, TASK_B, PolicyCode::InstanceUnavailable.code(), None),
        ],
    ));
    device
        .host
        .replace_schedule_explanation_on_idle_rest_key_for_test(latest(
            NOW_UNIX_MS,
            vec![
                a_far(NOW_UNIX_MS),
                waiting(B, TASK_B, PolicyCode::DeviceGroupWaiting.code()),
            ],
        ))
        .expect("the evaluation meanwhile");
    let before = head(&device.host);
    check(&device, NOW_UNIX_MS);
    assert_eq!(
        device.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest's claim ended on its key"
    );
    assert_eq!(
        claims_after(&device.host, device.ids[A], before).len(),
        1,
        "A's rest's claim"
    );
    assert!(
        idle_outcomes(&device.host, device.ids[A], before).is_empty(),
        "no rest recorded"
    );
    assert!(
        !admitted(&device.host, before, RETURN_HOME),
        "no return-home package run"
    );
    assert!(!device.rested(A), "A's stretch goes on");
    device.assert_took_nothing(B, before);
    device.close();
}
