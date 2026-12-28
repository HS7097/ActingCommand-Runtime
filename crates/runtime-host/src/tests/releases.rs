// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

#[test]
fn release_sets_switch_atomically_rollback_and_recover_without_duplicate_events() {
    let root = TempDir::new().expect("tempdir");
    let runtime_instance_id = instance_id();
    let (first, first_sources) = release_set(root.path(), "1.0.0", 'a');
    let (second, second_sources) = release_set(root.path(), "2.0.0", 'b');
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "neutral-release",
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");

    assert_eq!(
        host.stage_release_set(first.clone(), &first_sources)
            .expect("stage first"),
        first
    );
    host.stage_release_set(second.clone(), &second_sources)
        .expect("stage second");
    assert_eq!(
        host.activate_release_set(first.release_id())
            .expect("activate first"),
        first
    );
    assert_eq!(
        host.activate_release_set(second.release_id())
            .expect("activate second"),
        second
    );
    assert_eq!(
        host.rollback_release_set(first.release_id())
            .expect("rollback first"),
        first
    );
    assert_eq!(
        host.active_release_set().expect("active release"),
        Some(first.clone())
    );
    let mut client = TestClient::connect(&host);
    let events = projected_events(&mut client, EventQuery::default());
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == EventType::ReleaseStaged)
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == EventType::ReleaseActivated)
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == EventType::ReleaseRolledBack)
            .count(),
        1
    );
    drop(client);
    host.close().expect("close host");

    let reopened = RuntimeHost::start(
        RuntimeHostConfig::new(root.path(), b"rotated-fingerprint-salt"),
        Arc::new(FakeProvider::one(
            "neutral-release",
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("reopen runtime host");
    assert_eq!(
        reopened.active_release_set().expect("recovered release"),
        Some(first)
    );
    let mut client = TestClient::connect(&reopened);
    let events = projected_events(&mut client, EventQuery::default());
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == EventType::ReleaseStaged)
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type,
                    EventType::ReleaseActivated | EventType::ReleaseRolledBack
                )
            })
            .count(),
        3
    );
    drop(client);
    reopened.close().expect("close reopened host");
}

#[test]
fn committed_release_without_ledger_outcome_is_reconciled_on_restart() {
    let root = TempDir::new().expect("tempdir");
    let runtime_instance_id = instance_id();
    let (release, sources) = release_set(root.path(), "1.0.0", 'c');
    let database = Arc::new(
        RuntimeStateStore::open_database(root.path(), b"different-bootstrap-seed")
            .expect("runtime database"),
    );
    let limits = actingcommand_runtime_database::MaintenanceLimits::default();
    let maintenance = actingcommand_ledger::LedgerMaintenance::acquire(
        root.path(),
        true,
        limits,
        limits.deadline().expect("maintenance deadline"),
    )
    .expect("empty Ledger maintenance");
    maintenance
        .initialize_empty(&database)
        .expect("empty Ledger");
    let ledger = maintenance
        .open_writer(Arc::clone(&database), "legacy-release-spec".to_owned())
        .expect("empty Ledger writer");
    ledger.close().expect("close empty Ledger writer");
    let state = RuntimeStateStore::from_database(database).expect("runtime state");
    state
        .stage_release(release.clone(), &sources)
        .expect("stage legacy release");
    let preview = state
        .preview_release_transition(ReleaseTransitionKind::Activate, release.release_id())
        .expect("transition preview");
    state
        .commit_release_transition(&preview)
        .expect("commit transition without ledger outcome");
    drop(state);

    let reopened = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "neutral-release",
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("reopen runtime host");
    assert_eq!(
        reopened.active_release_set().expect("active release"),
        Some(release)
    );
    let mut client = TestClient::connect(&reopened);
    let events = projected_events(
        &mut client,
        EventQuery {
            event_type: Some(EventType::ReleaseActivated),
            ..EventQuery::default()
        },
    );
    assert_eq!(events.len(), 1);
    let ProjectionPayload::Full(payload) = &events[0].payload else {
        panic!("expected forensic release payload")
    };
    let EventPayload::Release(ReleasePayload::Activated(payload)) = payload.as_ref() else {
        panic!("expected release activation")
    };
    assert_eq!(
        payload.transition().validation_result(),
        StateValidationResult::Recovered
    );
    assert_eq!(
        payload.transition().recovery_action(),
        StateRecoveryAction::ReplayedCommitted
    );
    drop(client);
    reopened.close().expect("close reopened host");
}

#[test]
fn legacy_catalog_pointer_migrates_once_into_authoritative_state() {
    let root = TempDir::new().expect("tempdir");
    let runtime_instance_id = instance_id();
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "neutral-release",
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    let catalog = host
        .activate_policy_catalog(&policy_sources(1))
        .expect("activate catalog");
    host.close().expect("close host");

    let database =
        actingcommand_runtime_database::RuntimeDatabase::open_existing(root.path(), false)
            .expect("shared database");
    database
        .connection(
            actingcommand_runtime_database::DatabaseLocation::OpenExistingDatabase.location(),
        )
        .expect("connection")
        .execute_batch(
            "BEGIN IMMEDIATE;
             DELETE FROM state_documents WHERE state_key='policy.catalog.active';
             DELETE FROM state_document_history WHERE state_key='policy.catalog.active';
             COMMIT;",
        )
        .expect("prepare absent catalog pointer without changing ledger or key");
    drop(database);
    let legacy = root
        .path()
        .join("policy")
        .join("catalogs")
        .join("active.json");
    fs::write(
        &legacy,
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema_version": "actingcommand.catalog-state.v1",
            "generation": catalog,
        }))
        .expect("legacy pointer"),
    )
    .expect("write legacy pointer");

    let reopened = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "neutral-release",
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("reopen runtime host");
    assert_eq!(
        reopened
            .active_policy_catalog()
            .expect("active catalog")
            .expect("catalog")
            .catalog_hash(),
        catalog.catalog_hash()
    );
    assert!(!legacy.exists());
    let mut client = TestClient::connect(&reopened);
    let events = projected_events(
        &mut client,
        EventQuery {
            event_type: Some(EventType::StateMigrated),
            ..EventQuery::default()
        },
    )
    .into_iter()
    .filter(|event| {
        matches!(&event.payload, ProjectionPayload::Full(payload)
        if matches!(payload.as_ref(), EventPayload::State(StatePayload::Migrated(value))
            if value.migration().state_key() == "policy.catalog.active"))
    })
    .collect::<Vec<_>>();
    assert_eq!(events.len(), 1);
    let ProjectionPayload::Full(payload) = &events[0].payload else {
        panic!("expected forensic state payload")
    };
    let EventPayload::State(StatePayload::Migrated(payload)) = payload.as_ref() else {
        panic!("expected state migration")
    };
    assert_eq!(payload.migration().state_key(), "policy.catalog.active");
    drop(client);
    reopened
        .activate_policy_catalog(&policy_sources(2))
        .expect("activate later catalog");
    reopened.close().expect("close reopened host");

    // Workflow #109: a valid older pointer cannot authorize the latest catalog state.
    let database =
        actingcommand_runtime_database::RuntimeDatabase::open_existing(root.path(), false)
            .expect("existing fixture database");
    database.connection(actingcommand_runtime_database::DatabaseLocation::OpenExistingDatabase.location()).expect("connection")
        .execute_batch("BEGIN IMMEDIATE;
            DELETE FROM state_documents WHERE state_key='policy.catalog.active';
            DELETE FROM state_document_history WHERE state_key='policy.catalog.active' AND revision>1;
            INSERT INTO state_documents SELECT * FROM state_document_history WHERE state_key='policy.catalog.active' AND revision=1;
            COMMIT;")
        .expect("retain older valid State material with unchanged later Ledger facts");
    drop(database);
    let error = match RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "neutral-release",
            runtime_instance_id,
            Arc::new(FakeState::default()),
        )),
    ) {
        Err(error) => error,
        Ok(host) => {
            host.close().expect("close unexpected host");
            panic!("an older source must not authorize current State");
        }
    };
    assert_eq!(error.code(), "catalog_active_source_mismatch");
    assert!(error.is_fatal());
    // Fatal on top, so actingd exits 2 by it and the watchdog holds the root (row 5′).
    let outcome = error.daemon_outcome();
    assert_eq!(
        outcome.code().as_str(),
        "catalog_active_source_mismatch",
        "{outcome}"
    );
    assert_eq!(outcome.category().exit_code(), 2, "{outcome}");
}
