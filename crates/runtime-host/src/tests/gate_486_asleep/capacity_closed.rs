// SPDX-License-Identifier: AGPL-3.0-only

//! An asleep instance while the disk capacity gate is closed (since 0.12.198;
//! `contracts/capacity-admission.md`, "While the gate is closed"; `contracts/scheduling-blackout.md`,
//! "The idle plan behind a hold"): its startup package would be refused and not queued again, so no
//! task wakes it, due now or later, until the gate opens. An awake instance's due task stays due
//! behind the gate, as behind a pause, so a gate that closes for a moment puts nothing to sleep.

use super::*;
use crate::tests::gate_513_hot2::Volumes;
use actingcommand_contract::codes::SharedCode;

/// Above the default soft threshold.
const SUFFICIENT: u64 = 64 * 1024 * 1024 * 1024;

// The fixture's always due task and the timed one, whose time has not come. The gate closed: awake,
// the due task waits for the gate with no wake and counts due, and the timed one's time is the plan's
// wake; asleep, the plan has neither, and the planner wakes nothing. The gate open again: the round's
// pick is the task the instance is woken for, the plan names both, and the planner wakes it.
#[test]
fn capacity_closed_an_asleep_instance_is_woken_for_no_task_until_the_gate_opens() {
    let sleepy = Sleepy::start(&sources(&[budget_task(), timed_task()]), at(1, 6, 0));
    let free = Arc::new(AtomicU64::new(0));
    sleepy
        .host
        .replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&free))))
        .expect("the volumes' free space");
    let gate = SharedCode::CapacityAdmissionRefused.as_str();

    assert_eq!(
        deferred_by(&sleepy.evaluate(at(1, 6, 1)), TASK, gate),
        None,
        "the gate holds the task with no wake"
    );
    let awake = sleepy.plan();
    assert!(awake.due_now, "awake, it stays due: {awake:?}");
    assert_eq!(awake.next_wake_unix_ms, Some(TIMED_AT));

    sleepy.sleep(at(1, 6, 2));
    let closed_at = at(1, 6, 3);
    let cycle = sleepy.evaluate(closed_at);
    assert_eq!(deferred_by(&cycle, TASK, gate), None);
    assert_eq!(trigger_false_wake(&cycle, TIMED), Some(TIMED_AT));
    let asleep = sleepy.plan();
    assert!(
        !asleep.due_now && asleep.next_wake_unix_ms.is_none(),
        "asleep, nothing to wake it for: {asleep:?}"
    );
    let mut planner = stopped_planner(None);
    assert_eq!(
        planner.check(ALIAS, &STOP, stopped(), Some(asleep), closed_at),
        None,
        "not woken while the gate is closed"
    );

    free.store(SUFFICIENT, Ordering::Release);
    let opened_at = at(1, 6, 4);
    assert_eq!(
        deferred_by(
            &sleepy.evaluate(opened_at),
            TASK,
            PolicyCode::InstanceAsleepWakeDue.as_str()
        ),
        None
    );
    let open = sleepy.plan();
    assert!(open.due_now, "{open:?}");
    assert_eq!(open.next_wake_unix_ms, Some(TIMED_AT));
    assert_eq!(
        planner.check(ALIAS, &STOP, stopped(), Some(open), opened_at),
        Some(STOP_WAKE),
        "woken in the round after the gate opened"
    );
    sleepy.close();
}
