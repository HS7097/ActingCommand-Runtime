// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #398 RD-2 (model-398 v1.1 §4.2, §4.3, §4.6 and §12 rows RD-2-T2, T3, T5, T6, T7,
// T8, T10): the link state machine of the bound handsets and their watch, driven by hand-given
// times and lists; no device, no process, no host. Every expected value comes from the model:
// the state table of §4.2, the restore steps and watch restarts of §4.3 and the keys of §4.6,
// each timing row run under two configurations so the behaviour follows the configuration.

use super::*;

const ALIAS_A: &str = "handset-a";
const ALIAS_B: &str = "handset-b";

fn instance() -> InstanceId {
    *actingcommand_contract::IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

// The defaults of model-398 §4.6, with the settle wait and the offline action given.
fn config(settle_ms: u64, offline_action: OfflineAction) -> DeviceLinkConfig {
    DeviceLinkConfig {
        watch_restart_backoff_ms: vec![1_000, 5_000, 30_000],
        watch_restart_limit: 5,
        watch_restart_window_ms: 600_000,
        settle_ms,
        offline_action,
        restore_retry_ms: vec![5_000, 15_000, 60_000],
    }
}

fn links(states: &[(&str, DeviceLinkState)]) -> BTreeMap<String, DeviceLinkState> {
    states
        .iter()
        .map(|(alias, state)| ((*alias).to_owned(), *state))
        .collect()
}

// A machine of one handset whose first list found it prepared at `device`.
fn linked_machine(handset: InstanceId, config: &DeviceLinkConfig) -> LinkMachine {
    let mut machine = LinkMachine::new([(handset, ALIAS_A.to_owned())]);
    machine.watch_opened();
    let first = machine.on_links(
        0,
        config,
        &links(&[(ALIAS_A, DeviceLinkState::Device)]),
        &BTreeSet::from([handset]),
    );
    assert_eq!(
        first.links,
        [LinkAction::Linked {
            instance_id: handset
        }]
    );
    machine
}

fn prepares(actions: &LinkActions) -> usize {
    actions
        .links
        .iter()
        .filter(|action| matches!(action, LinkAction::Prepare { .. }))
        .count()
}

#[test]
fn rd2_t2_leaving_device_waits_once_per_state_and_holds_the_handset() {
    let config = config(3_000, OfflineAction::Wait);
    let handset = instance();
    let mut machine = linked_machine(handset, &config);
    assert_eq!(machine.hold(handset), None);
    let absent = links(&[(ALIAS_A, DeviceLinkState::Absent)]);
    assert_eq!(
        machine
            .on_links(10, &config, &absent, &BTreeSet::new())
            .links,
        [LinkAction::Waiting {
            instance_id: handset,
            state: DeviceLinkState::Absent
        }]
    );
    assert_eq!(machine.hold(handset), Some(DeviceLinkState::Absent));
    // The same state again records nothing.
    assert!(
        machine
            .on_links(20, &config, &absent, &BTreeSet::new())
            .links
            .is_empty()
    );
    // Another state while away is its own wait.
    assert_eq!(
        machine
            .on_links(
                30,
                &config,
                &links(&[(ALIAS_A, DeviceLinkState::NoPermissions)]),
                &BTreeSet::new()
            )
            .links,
        [LinkAction::Waiting {
            instance_id: handset,
            state: DeviceLinkState::NoPermissions
        }]
    );
    // Another instance is never held.
    assert_eq!(machine.hold(instance()), None);
}

#[test]
fn rd2_t3_the_preparation_is_queued_only_after_the_settle_wait() {
    for settle_ms in [0, 3_000] {
        let config = config(settle_ms, OfflineAction::Wait);
        let handset = instance();
        let mut machine = linked_machine(handset, &config);
        machine.on_links(
            100,
            &config,
            &links(&[(ALIAS_A, DeviceLinkState::Absent)]),
            &BTreeSet::new(),
        );
        let back = machine.on_links(
            1_000,
            &config,
            &links(&[(ALIAS_A, DeviceLinkState::Device)]),
            &BTreeSet::from([handset]),
        );
        assert_eq!(
            back.links,
            [LinkAction::LinkState {
                instance_id: handset,
                state: DeviceLinkState::Device
            }],
            "settle {settle_ms}"
        );
        if settle_ms > 0 {
            assert_eq!(
                prepares(&machine.on_tick(1_000 + settle_ms - 1, &config)),
                0,
                "settle {settle_ms}: not before the wait"
            );
        }
        assert_eq!(
            machine.on_tick(1_000 + settle_ms, &config).links,
            [LinkAction::Prepare {
                instance_id: handset
            }],
            "settle {settle_ms}"
        );
        // Queued once; the preparation passed: restored, nothing holds the handset.
        assert_eq!(prepares(&machine.on_tick(1_000_000, &config)), 0);
        assert_eq!(
            machine.on_prepared(1_000_001, &config, handset, true).links,
            [LinkAction::Restored {
                instance_id: handset
            }]
        );
        assert_eq!(machine.hold(handset), None);
    }
}

#[test]
fn rd2_t5_offline_sends_one_reconnect_per_episode_only_under_kick_once() {
    for (action, expected) in [(OfflineAction::KickOnce, 2), (OfflineAction::Wait, 0)] {
        let config = config(3_000, action);
        let handset = instance();
        let mut machine = linked_machine(handset, &config);
        let offline = links(&[(ALIAS_A, DeviceLinkState::Offline)]);
        let device = links(&[(ALIAS_A, DeviceLinkState::Device)]);
        let mut reconnects = 0;
        for (at, list) in [
            (10, &offline),
            (20, &offline),
            (30, &device),
            (40, &offline),
            (50, &offline),
        ] {
            reconnects += machine
                .on_links(at, &config, list, &BTreeSet::new())
                .links
                .iter()
                .filter(|action| matches!(action, LinkAction::Reconnect { .. }))
                .count();
        }
        assert_eq!(reconnects, expected, "{action:?}");
    }
}

#[test]
fn rd2_t6_unauthorized_only_waits() {
    let config = config(3_000, OfflineAction::KickOnce);
    let handset = instance();
    let mut machine = linked_machine(handset, &config);
    let actions = machine.on_links(
        10,
        &config,
        &links(&[(ALIAS_A, DeviceLinkState::Unauthorized)]),
        &BTreeSet::new(),
    );
    assert_eq!(
        actions.links,
        [LinkAction::Waiting {
            instance_id: handset,
            state: DeviceLinkState::Unauthorized
        }]
    );
    assert!(machine.on_tick(10_000_000, &config).links.is_empty());
    assert_eq!(machine.hold(handset), Some(DeviceLinkState::Unauthorized));
}

#[test]
fn rd2_t7_a_link_that_flaps_faster_than_the_settle_wait_is_prepared_once() {
    for settle_ms in [500, 3_000] {
        let config = config(settle_ms, OfflineAction::Wait);
        let handset = instance();
        let mut machine = linked_machine(handset, &config);
        let mut queued = 0;
        let mut at = 1_000;
        for state in [
            DeviceLinkState::Absent,
            DeviceLinkState::Device,
            DeviceLinkState::Offline,
            DeviceLinkState::Device,
            DeviceLinkState::Absent,
            DeviceLinkState::Device,
        ] {
            machine.on_links(at, &config, &links(&[(ALIAS_A, state)]), &BTreeSet::new());
            at += settle_ms / 2;
            queued += prepares(&machine.on_tick(at, &config));
        }
        assert_eq!(queued, 0, "settle {settle_ms}: nothing while it flaps");
        // Stable at `device` since the last list: one preparation once the wait has passed.
        let stable_since = at - settle_ms / 2;
        queued += prepares(&machine.on_tick(stable_since + settle_ms, &config));
        queued += prepares(&machine.on_tick(stable_since + 10 * settle_ms, &config));
        assert_eq!(queued, 1, "settle {settle_ms}");
    }
}

#[test]
fn rd2_t8_the_watch_restarts_by_its_backoff_until_the_window_s_limit() {
    for limit in [2, 3] {
        let mut config = config(3_000, OfflineAction::Wait);
        config.watch_restart_limit = limit;
        let handset_a = instance();
        let handset_b = instance();
        let mut machine = LinkMachine::new([
            (handset_a, ALIAS_A.to_owned()),
            (handset_b, ALIAS_B.to_owned()),
        ]);
        machine.watch_opened();
        let mut now = 0;
        for restart in 0..limit {
            let ended = machine.on_watch_ended(now, &config, DeviceWatchProblem::Exited);
            assert_eq!(
                ended,
                LinkActions::default(),
                "limit {limit} restart {restart}"
            );
            let wait = config.restart_backoff_ms(usize::try_from(restart).expect("index"));
            assert_eq!(
                machine.on_tick(now + wait - 1, &config).watch,
                None,
                "limit {limit}: not before its wait"
            );
            now += wait;
            assert_eq!(
                machine.on_tick(now, &config).watch,
                Some(WatchAction::Restart {
                    problem: DeviceWatchProblem::Exited
                }),
                "limit {limit} restart {restart}"
            );
        }
        // One end more within the window than the limit: failed, every handset unwatched.
        let failed = machine.on_watch_ended(now, &config, DeviceWatchProblem::Exited);
        assert_eq!(
            failed.watch,
            Some(WatchAction::Failed {
                problem: DeviceWatchProblem::RestartBudgetSpent
            }),
            "limit {limit}"
        );
        assert_eq!(
            failed.links,
            [
                LinkAction::Waiting {
                    instance_id: handset_a.min(handset_b),
                    state: DeviceLinkState::Unwatched
                },
                LinkAction::Waiting {
                    instance_id: handset_a.max(handset_b),
                    state: DeviceLinkState::Unwatched
                },
            ],
            "limit {limit}"
        );
        assert_eq!(machine.hold(handset_a), Some(DeviceLinkState::Unwatched));
        assert_eq!(machine.on_tick(now + 3_600_000, &config).watch, None);
        // A person's self-check starts it again at the next tick.
        machine.rewatch(now + 10);
        assert_eq!(
            machine.on_tick(now + 10, &config).watch,
            Some(WatchAction::Restart {
                problem: DeviceWatchProblem::RestartBudgetSpent
            })
        );
        assert_eq!(machine.hold(handset_a), None);
    }
    // An output of unknown shape fails the watch at once.
    let config = config(3_000, OfflineAction::Wait);
    let handset = instance();
    let mut machine = LinkMachine::new([(handset, ALIAS_A.to_owned())]);
    machine.watch_opened();
    assert_eq!(
        machine
            .on_watch_ended(0, &config, DeviceWatchProblem::ProtocolInvalid)
            .watch,
        Some(WatchAction::Failed {
            problem: DeviceWatchProblem::ProtocolInvalid
        })
    );
}

const OVERDUE: WatchAction = WatchAction::Failed {
    problem: DeviceWatchProblem::FirstListOverdue,
};

// Since 0.12.198: an opened watch gives no list. Nothing is told before its time; at its time it is
// told once as a failed watch and every handset waits `unwatched`. Its first list, whenever it comes,
// is the watch's recovery, told once: a handset at `device` is prepared after the settle wait, one
// that is gone waits as gone, and a step to `unwatched` still under way then no longer stands. A first
// list in time is awaited no more.
#[test]
fn rd2_t8_a_first_list_that_does_not_come_is_told_once_until_it_comes() {
    let config = config(3_000, OfflineAction::Wait);
    for due_ms in [500, 12_000] {
        let (a, b) = (instance(), instance());
        let mut machine = LinkMachine::new([(a, ALIAS_A.to_owned()), (b, ALIAS_B.to_owned())]);
        machine.watch_opened();
        machine.await_first_list(due_ms);
        assert_eq!(
            machine.on_tick(due_ms - 1, &config),
            LinkActions::default(),
            "due {due_ms}: not before its time"
        );
        let unwatched = |instance_id| LinkAction::Waiting {
            instance_id,
            state: DeviceLinkState::Unwatched,
        };
        assert_eq!(
            machine.on_tick(due_ms, &config),
            LinkActions {
                watch: Some(OVERDUE),
                links: vec![unwatched(a.min(b)), unwatched(a.max(b))],
            },
            "due {due_ms}"
        );
        for handset in [a, b] {
            assert_eq!(machine.hold(handset), Some(DeviceLinkState::Unwatched));
            assert_eq!(
                machine.alias_for(handset, &unwatched(handset)),
                machine.alias(handset)
            );
        }
        let later = due_ms + 3_600_000;
        assert_eq!(
            machine.on_tick(later, &config),
            LinkActions::default(),
            "due {due_ms}: told once"
        );

        let first = links(&[
            (ALIAS_A, DeviceLinkState::Device),
            (ALIAS_B, DeviceLinkState::Absent),
        ]);
        let listed = machine.on_links(later, &config, &first, &BTreeSet::from([a, b]));
        assert_eq!(listed.watch, Some(WatchAction::Recovered), "due {due_ms}");
        assert_eq!(listed.links.len(), 2, "{listed:?}");
        for step in [
            LinkAction::LinkState {
                instance_id: a,
                state: DeviceLinkState::Device,
            },
            LinkAction::Waiting {
                instance_id: b,
                state: DeviceLinkState::Absent,
            },
        ] {
            assert!(listed.links.contains(&step), "{step:?} in {listed:?}");
        }
        for handset in [a, b] {
            assert_eq!(machine.alias_for(handset, &unwatched(handset)), None);
        }
        assert_eq!(machine.hold(a), None);
        assert_eq!(machine.hold(b), Some(DeviceLinkState::Absent));
        assert_eq!(
            machine.on_links(later + 1, &config, &first, &BTreeSet::new()),
            LinkActions::default(),
            "due {due_ms}: a list as any other"
        );
        assert_eq!(
            machine.on_tick(later + 3_000, &config).links,
            [LinkAction::Prepare { instance_id: a }]
        );
        assert_eq!(
            machine.on_prepared(later + 3_001, &config, a, true).links,
            [LinkAction::Restored { instance_id: a }]
        );
    }

    let handset = instance();
    let mut machine = LinkMachine::new([(handset, ALIAS_A.to_owned())]);
    machine.watch_opened();
    machine.await_first_list(12_000);
    let in_time = machine.on_links(
        11_999,
        &config,
        &links(&[(ALIAS_A, DeviceLinkState::Device)]),
        &BTreeSet::from([handset]),
    );
    assert_eq!(in_time.watch, None);
    assert_eq!(machine.on_tick(3_600_000, &config), LinkActions::default());
}

// Since 0.12.198: a watch told `first_list_overdue` that then ends is started again by the restarts'
// budget as any watch, and the new one has its own time. A person's self-check meanwhile starts
// another at the next tick, as after a failure; when that one's first list is overdue too, the
// handset, which the self-check's preparation may have made available, waits `unwatched` again.
#[test]
fn rd2_t8_an_overdue_watch_is_started_again_by_its_end_or_a_persons_self_check() {
    let config = config(3_000, OfflineAction::Wait);
    let handset = instance();
    let mut machine = LinkMachine::new([(handset, ALIAS_A.to_owned())]);
    machine.watch_opened();
    machine.await_first_list(100);
    assert_eq!(machine.on_tick(100, &config).watch, Some(OVERDUE));

    assert_eq!(
        machine.on_watch_ended(200, &config, DeviceWatchProblem::Exited),
        LinkActions::default()
    );
    assert_eq!(machine.hold(handset), Some(DeviceLinkState::Unwatched));
    let restart_ms = 200 + config.restart_backoff_ms(0);
    assert_eq!(
        machine.on_tick(restart_ms, &config).watch,
        Some(WatchAction::Restart {
            problem: DeviceWatchProblem::Exited
        })
    );
    machine.watch_opened();
    machine.await_first_list(restart_ms + 100);
    assert_eq!(
        machine.on_tick(restart_ms + 100, &config),
        LinkActions {
            watch: Some(OVERDUE),
            links: Vec::new(),
        },
        "the handset waits already"
    );

    let checked_ms = restart_ms + 200;
    machine.rewatch(checked_ms);
    assert_eq!(machine.hold(handset), None);
    assert_eq!(
        machine.on_tick(checked_ms, &config).watch,
        Some(WatchAction::Restart {
            problem: DeviceWatchProblem::RestartBudgetSpent
        })
    );
    machine.watch_opened();
    machine.await_first_list(checked_ms + 100);
    assert_eq!(
        machine.on_tick(checked_ms + 100, &config),
        LinkActions {
            watch: Some(OVERDUE),
            links: vec![LinkAction::Waiting {
                instance_id: handset,
                state: DeviceLinkState::Unwatched
            }],
        }
    );
    assert_eq!(machine.hold(handset), Some(DeviceLinkState::Unwatched));
}

#[test]
fn rd2_t10_a_failed_preparation_is_tried_again_after_each_retry_wait_until_they_are_used() {
    for retries in [vec![5_000, 15_000, 60_000], vec![1_000]] {
        let mut config = config(0, OfflineAction::Wait);
        config.restore_retry_ms.clone_from(&retries);
        let handset = instance();
        let mut machine = linked_machine(handset, &config);
        machine.on_links(
            10,
            &config,
            &links(&[(ALIAS_A, DeviceLinkState::Absent)]),
            &BTreeSet::new(),
        );
        machine.on_links(
            20,
            &config,
            &links(&[(ALIAS_A, DeviceLinkState::Device)]),
            &BTreeSet::new(),
        );
        let mut now = 20;
        assert_eq!(prepares(&machine.on_tick(now, &config)), 1);
        for wait in &retries {
            assert!(
                machine
                    .on_prepared(now, &config, handset, false)
                    .links
                    .is_empty()
            );
            assert_eq!(prepares(&machine.on_tick(now + wait - 1, &config)), 0);
            now += wait;
            assert_eq!(prepares(&machine.on_tick(now, &config)), 1, "{retries:?}");
        }
        // The waits are used up: the Runtime waits for the link or a person.
        assert!(
            machine
                .on_prepared(now, &config, handset, false)
                .links
                .is_empty()
        );
        assert_eq!(prepares(&machine.on_tick(now + 3_600_000, &config)), 0);
        assert_eq!(machine.hold(handset), None);
    }
}

/// Workflow #437 AG-1: the reconnects of `actions`, by handset, in id order.
fn reconnects(actions: &LinkActions) -> Vec<InstanceId> {
    let mut sent = actions
        .links
        .iter()
        .filter_map(|action| match action {
            LinkAction::Reconnect { instance_id } => Some(*instance_id),
            _ => None,
        })
        .collect::<Vec<_>>();
    sent.sort();
    sent
}

// Workflow #437 AG-1 (the coordinator's rulings of 12-05, 5): handsets A and B the machine keys to
// one device send one reconnect per `offline` episode of it, the first of them in id order, while
// each waits on its own; a handset C alone on its device beside them sends its own. Back at
// `device`, the next episode sends one again, also when the members' lists come one after the
// other: the member listed second counts the first one's reconnect as its own.
#[test]
fn ag1_one_offline_episode_of_a_device_sends_one_reconnect_whatever_its_members() {
    const ALIAS_C: &str = "handset-c";
    let config = config(3_000, OfflineAction::KickOnce);
    let (a, b, c) = (instance(), instance(), instance());
    let device = a.min(b);
    let mut machine = LinkMachine::new([
        (a, ALIAS_A.to_owned()),
        (b, ALIAS_B.to_owned()),
        (c, ALIAS_C.to_owned()),
    ])
    .with_devices(BTreeMap::from([(a, device), (b, device)]));
    machine.watch_opened();
    let all = |state| links(&[(ALIAS_A, state), (ALIAS_B, state), (ALIAS_C, state)]);
    machine.on_links(
        0,
        &config,
        &all(DeviceLinkState::Device),
        &BTreeSet::from([a, b, c]),
    );

    let first = machine.on_links(
        10,
        &config,
        &all(DeviceLinkState::Offline),
        &BTreeSet::new(),
    );
    let mut expected = vec![device, c];
    expected.sort();
    assert_eq!(reconnects(&first), expected);
    let waits = first
        .links
        .iter()
        .filter(|action| matches!(action, LinkAction::Waiting { .. }))
        .count();
    assert_eq!(waits, 3, "each handset waits: {first:?}");
    assert!(
        reconnects(&machine.on_links(
            20,
            &config,
            &all(DeviceLinkState::Offline),
            &BTreeSet::new()
        ))
        .is_empty(),
        "the same list sends nothing"
    );

    machine.on_links(30, &config, &all(DeviceLinkState::Device), &BTreeSet::new());
    let (later, earlier) = if device == a {
        (ALIAS_B, ALIAS_A)
    } else {
        (ALIAS_A, ALIAS_B)
    };
    let one = machine.on_links(
        40,
        &config,
        &links(&[(later, DeviceLinkState::Offline)]),
        &BTreeSet::new(),
    );
    let other = machine.on_links(
        50,
        &config,
        &links(&[(earlier, DeviceLinkState::Offline)]),
        &BTreeSet::new(),
    );
    assert_eq!(
        reconnects(&one).len() + reconnects(&other).len(),
        1,
        "one reconnect for the device's episode: {one:?} {other:?}"
    );
}

// Workflow #513 (handsets removed and added while the Runtime runs): A and B, two applications of one
// phone, at `device`; B removed. A list of the running watch, which still names B, moves A alone, with
// the phone's one reconnect. B's alias added again under a new id: until a watch that lists it runs, the
// running one's list, which names the alias by the phone it had, is not read for it; then it waits as
// its own handset, the episode's reconnect sent already. The last handset gone and the watch closed, the
// next one added opens a watch.
#[test]
fn hot5_l1_a_removed_handset_is_read_no_more_and_its_alias_waits_for_a_watch_that_lists_it() {
    let config = config(3_000, OfflineAction::KickOnce);
    let (a, b) = (instance(), instance());
    let mut machine = LinkMachine::new([(a, ALIAS_A.to_owned()), (b, ALIAS_B.to_owned())])
        .with_devices(BTreeMap::from([(a, a), (b, a)]));
    machine.watch_opened();
    let both = |state| links(&[(ALIAS_A, state), (ALIAS_B, state)]);
    machine.on_links(
        0,
        &config,
        &both(DeviceLinkState::Device),
        &BTreeSet::from([a, b]),
    );
    machine.forget(b);
    assert_eq!(machine.alias(b), None);
    let offline = DeviceLinkState::Offline;
    let moved = machine.on_links(1, &config, &both(offline), &BTreeSet::new());
    assert_eq!(
        moved.links,
        [
            LinkAction::Waiting {
                instance_id: a,
                state: offline
            },
            LinkAction::Reconnect { instance_id: a }
        ]
    );

    let again = instance();
    machine.on_device(again, a);
    assert_eq!(machine.add(again, ALIAS_B.to_owned()), Joined::Relist);
    let stale = machine.on_links(2, &config, &both(offline), &BTreeSet::new());
    assert!(stale.links.is_empty(), "{stale:?}");
    machine.watch_opened();
    let listed = machine.on_links(3, &config, &both(offline), &BTreeSet::new());
    assert_eq!(
        listed.links,
        [LinkAction::Waiting {
            instance_id: again,
            state: offline
        }]
    );

    machine.forget(a);
    machine.forget(again);
    assert!(!machine.watches_handsets());
    machine.watch_closed();
    assert_eq!(machine.add(b, ALIAS_B.to_owned()), Joined::Open);
}

// Since 0.12.197 (production, 2026-12-28): a lost link can be why a capture failed, and why a read
// of the display's geometry failed or found the producer of the frame gone. It is never why a frame
// the device delivered could not be mapped or measured, or an input could not be mapped to it,
// although those failures have the same projection.
#[test]
fn rd2_t4_a_lost_link_explains_the_devices_failures_and_none_of_the_display() {
    use super::super::contained_task::{
        geometry_read_failure, input_send_failure, safe_area_refusal,
        task_geometry_conclusion_error, task_geometry_error,
    };
    use crate::display_safe_area::SafeAreaRefusal;
    use actingcommand_contract::codes::SharedCode;
    use actingcommand_contract::{
        TaskGeometryAspectMismatch, TaskGeometryConclusion, TaskGeometryUnknownReason,
    };
    use actingcommand_display_adapter::InputSendError;
    use actingcommand_execution_kernel::ExecutionKernelCode;

    let handset = instance();
    let unknown =
        |reason| task_geometry_conclusion_error(TaskGeometryConclusion::Unknown { reason });
    for (case, error) in [
        (
            "a failed capture",
            RuntimeHostError::request(
                SharedCode::CaptureBackendOperationFailed.code(),
                HostLocation::RunContainedTaskCapture,
                RuntimeErrorCode::CaptureFailed,
            ),
        ),
        (
            "a failed read of the geometry",
            geometry_read_failure(
                RuntimeHostError::instance_fault(
                    ExecutionKernelCode::CaptureGeometryReadFailed.code(),
                    HostLocation::ObserveTaskGeometry,
                    RuntimeErrorCode::CaptureFailed,
                    handset,
                ),
                handset,
            ),
        ),
        (
            "a producer gone at the read",
            unknown(TaskGeometryUnknownReason::ProducerUnavailable),
        ),
    ] {
        assert!(lost_link_explains(&error), "{case}: {error:?}");
    }
    for (case, error) in [
        (
            "a refused display map",
            safe_area_refusal(
                SafeAreaRefusal::ModelUndeclared {
                    directory: PathBuf::from("neutral-declarations"),
                },
                "neutral.model",
                720,
                1280,
            ),
        ),
        (
            "an input outside its box",
            *input_send_failure(InputSendError::OutOfBounds).error,
        ),
        (
            "a frame of another ratio than its display",
            task_geometry_conclusion_error(TaskGeometryConclusion::AspectMismatch {
                reason: TaskGeometryAspectMismatch::FrameAndLogicalDisplayDiffer,
            }),
        ),
        (
            "a source without a rotation",
            unknown(TaskGeometryUnknownReason::RotationUnavailable),
        ),
        (
            "the run's own account",
            task_geometry_error(HostCode::ContainedTaskGeometryInputPrerequisiteMissing),
        ),
        // Since 0.12.198.
        (
            "a verdict of the run itself",
            RuntimeHostError::request(
                HostCode::CapturePressurePauseStopped,
                HostLocation::AdmitContainedTaskCapture,
                RuntimeErrorCode::CaptureFailed,
            )
            .into_run_verdict(),
        ),
    ] {
        assert!(!lost_link_explains(&error), "{case}: {error:?}");
    }
}
