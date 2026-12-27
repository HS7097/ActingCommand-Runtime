// SPDX-License-Identifier: AGPL-3.0-only

//! External runners R3 (`contracts/scheduling-blackout.md`, "Order of the deferrals", position 5b): a
//! sleeping application is not woken for a task whose package needs an external runner that is not
//! attached to it, and the task keeps no awake one from its idle action.
//!
//! The replay instance and the timed task of #486 ASLEEP-4 ([`super::TIMED`]), whose package is the
//! one of `gate_513_b1_1b::external_runners`: an external step of it names the kind `ONE`. The
//! configuration's one registration is of that kind, as one written before the attachment was
//! (without `kind`, `home` and `instance`) or attached to the instance. Every idle check is the
//! host's own, on the plan its own evaluated cycle leaves; no run of the task is started, so no
//! program is.

use super::*;
use crate::tests::gate_513_b1_1b::external_runners::{ONE, external_package};
use actingcommand_runtime_config::{ConfigCode, EXTERNAL_RUNNERS};

/// The replay instance awake at 06:00 of day 1, its emulator running, with the timed task alone, on
/// the registration of before or, with `attached`, on one attached to it.
fn runner_replay(attached: bool) -> Replay {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(at(1, 6, 0), 0));
    let state = device_state();
    let package = external_package(&root);
    let home = root.path().join("runner");
    let mut runner = json!({
        "program": home.join("runner.bin"),
        "max_ms": 1000,
        "device_access": "lent"
    });
    if attached {
        runner["home"] = json!(home);
        runner["instance"] = json!(ALIAS);
    }
    let mut manifest = stop_emulator_manifest(registered);
    manifest.parameters.push(ConfigParameter {
        key: EXTERNAL_RUNNERS.to_owned(),
        value: FactScalar::String(json!({ONE: runner}).to_string()),
        source: ConfigParameterSource::Explicit,
        settable: false,
    });
    let host = RuntimeHost::start(
        incident_config(&root, registered, &clock, &state, Path::new(&package))
            .with_config_manifest(manifest),
        Arc::new(FakeProvider::one(ALIAS, registered, Arc::clone(&state))),
    )
    .expect("start the replay's host");
    host.activate_policy_catalog(&sources(&[timed_task()]))
        .expect("activate the timed task's catalogue");
    Replay {
        host,
        clock,
        state,
        registered,
        approved: BTreeSet::new(),
        root,
    }
}

// The registration of before. Awake twenty minutes ahead of the task's time, the decision keeps that
// time as its own wake and the plan names none (the look ahead before a candidate's time), so the
// idle action is taken with no wake planned; asleep through the task's time and ten minutes on, the
// task is eligible and waits with no wake of its own, the plan counts it neither due nor a wake, and
// nothing wakes the instance. With a copy attached to the instance the plan's wake is the task's time,
// closer than the minimum gap, and the instance is kept awake for it.
#[test]
fn external_r3_a_task_whose_runner_is_not_attached_wakes_no_sleeping_application() {
    let replay = runner_replay(false);
    let before = head(&replay.host);
    assert_eq!(
        trigger_false_wake(&replay.cycle(at(1, 6, 10)), TIMED),
        Some(TIMED_AT),
        "the decision keeps its own wake"
    );
    let read = replay.plan();
    assert!(
        !read.due_now && read.next_wake_unix_ms.is_none(),
        "no wake from the trigger's time: {read:?}"
    );
    assert_eq!(
        replay.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the stop ended"
    );
    assert_eq!(
        kept_rows(&replay.host),
        Some(vec![stopped_row_without_wake()]),
        "kept stopped, no wake planned"
    );
    replay.cycle(TIMED_AT - LEAD_MS);
    for now in [TIMED_AT, TIMED_AT + 10 * MINUTE_MS] {
        assert_eq!(
            deferred_by(
                &replay.cycle(now),
                TIMED,
                ConfigCode::ExternalRunnerNotAttached.as_str()
            ),
            None,
            "it waits with no wake at {now}"
        );
        let read = replay.plan();
        assert!(
            !read.due_now && read.next_wake_unix_ms.is_none(),
            "neither due nor a wake at {now}: {read:?}"
        );
    }
    assert_eq!(
        replay.records(before),
        [stop_record()],
        "one stop and no wake"
    );
    assert_eq!(
        emulator_starts(&replay.state),
        0,
        "nothing started the emulator"
    );
    replay.close();

    let attached = runner_replay(true);
    assert_eq!(
        trigger_false_wake(&attached.cycle(at(1, 6, 10)), TIMED),
        Some(TIMED_AT)
    );
    let read = attached.plan();
    assert!(
        !read.due_now && read.next_wake_unix_ms == Some(TIMED_AT),
        "the task's time is the wake: {read:?}"
    );
    assert!(attached.claims_free(), "no idle action was asked for");
    assert_eq!(stops(&attached.state), 0, "kept awake for it");
    attached.close();
}
