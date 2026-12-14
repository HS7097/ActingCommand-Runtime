// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

// Workflow #513 A3 (0.12.137): moved here from `agent_sessions.rs`, which went with the agent
// dispatcher; the start it reads has no agent dispatcher's step any more.
//
// Workflow #381 R4a / R6 gate (a read count, not a wall clock): on a Ledger with more unrelated
// events than two recovery pages, the writer commands from the fact store recovery to the end
// of the recovery include no whole-Ledger query, and none returns more than one recovery page of
// events.
#[test]
fn startup_recovery_reads_bounded_pages_and_no_whole_ledger_query() {
    let page_events = u64::try_from(crate::recovery_read::RECOVERY_PAGE_EVENTS).expect("page size");
    let root = TempDir::new().expect("tempdir");
    let runtime_instance_id = instance_id();
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    let mut client = TestClient::connect(&host);
    record_unrelated_client_actions(&mut client, 2 * crate::recovery_read::RECOVERY_PAGE_EVENTS);
    host.record_policy_planning_signal(planning_signal(PolicyPlanningSignalKind::TimelineReached))
        .expect("planning signal");
    drop(client);
    host.close().expect("close runtime");

    let reopened = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("reopen runtime");
    let recovery = reopened.startup_recovery_for_test();
    for (step, millis) in [
        ("fact_store", recovery.fact_store_ms),
        ("monitor_registry", recovery.monitor_registry_ms),
        ("policy_host", recovery.policy_host_ms),
        ("policy_dispatches", recovery.policy_dispatches_ms),
        ("policy_outcomes", recovery.policy_outcomes_ms),
        ("approvals", recovery.approvals_ms),
        ("runtime_state", recovery.runtime_state_ms),
        ("recovery", recovery.recovery_ms),
        (
            "connection_longest_wait",
            recovery.connection_longest_wait_ms,
        ),
    ] {
        assert!(millis.is_some(), "{step} was not timed");
    }
    assert!(recovery.writer.commands > 0);
    assert!(recovery.writer.longest.is_some());
    assert!(
        recovery.writer.largest_read_events > 0,
        "the recovery read the Ledger"
    );
    assert!(
        recovery.writer.largest_read_events <= page_events,
        "one recovery read returned {} events",
        recovery.writer.largest_read_events
    );
    assert_eq!(
        recovery.writer.whole_ledger_queries, 0,
        "a recovery read queried the whole Ledger"
    );
    reopened.close().expect("close reopened runtime");
}

fn record_unrelated_client_actions(client: &mut TestClient, count: usize) {
    for _ in 0..count {
        let request = client.request(RuntimeOperation::RecordClientAction {
            action: ClientActionRecord::new(
                "settings",
                "account_token",
                ClientActionKind::Input,
                Some(POLICY_INSTANCE_ALIAS.to_owned()),
                Some(ClientActionValue::Redacted {
                    sha256: format!("sha256:{}", "e".repeat(64)),
                    byte_count: 24,
                }),
            )
            .expect("client action"),
        });
        assert!(matches!(
            client.send(&request).result(),
            Some(RuntimeResult::ClientActionRecorded)
        ));
    }
}

fn planning_signal(kind: PolicyPlanningSignalKind) -> PolicyPlanningSignalEventData {
    PolicyPlanningSignalEventData {
        signal_id: "signal:paged-recovery-0".to_owned(),
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        task_id: None,
        kind,
        outcome: planning_signal_outcome(kind),
        observed_at_unix_ms: unix_ms_now().expect("wall clock"),
        detection_budget: None,
    }
}
