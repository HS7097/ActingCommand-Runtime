// SPDX-License-Identifier: AGPL-3.0-only

//! A start that finds its stored release or state records at odds with each other refuses with a
//! fatal outcome (`contracts/runtime-outcomes.md`, "Categories and exit codes"): what it met is on
//! the disk, so the same root refuses every start after it, and the watchdog holds it instead of
//! starting it again (`contracts/runtime-watchdog.md`, row 5′). One case of each kind of record:
//! the release pointer's history, a state document's history, a frozen release member's
//! projection entry, the ledger's record of a release switch, the monitor journal the ledger
//! recorded as imported, and the persisted scheduling pauses. Each root is refused twice,
//! unchanged between the two starts.

use super::*;
use crate::events::RuntimeEvents;
use actingcommand_contract::outcome::{Category, Detail};
use actingcommand_contract::{
    AuditInput, FactScalar, MAX_MONITOR_IMPORT_BYTES, ReleasePayloadDraft, RuntimeFactRecord,
    RuntimeFactScope,
};
use actingcommand_ledger::LedgerMaintenance;
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, RuntimeDatabase};

/// The salt of `config`, also the State database's bootstrap seed, and the offline writer's owner.
const SALT: &[u8] = b"runtime-host-test-salt";
const WRITER: &str = "stored-state-offline-writer";

/// A closed state root whose release baseline froze one release that was active before the
/// ledger's release records (a generation, its transition and its pointer), and that staged
/// another release after it.
struct StoredReleases {
    root: TempDir,
    instance: InstanceId,
    /// The release staged after the baseline, never switched to.
    staged: String,
}

fn start(root: &TempDir, instance: InstanceId) -> RuntimeHostResult<RuntimeHost> {
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(
            "neutral-release",
            instance,
            Arc::new(FakeState::default()),
        )),
    )
}

fn offline_ledger(root: &TempDir, fresh: bool, database: &Arc<RuntimeDatabase>) -> GlobalLedger {
    let limits = MaintenanceLimits::default();
    let maintenance = LedgerMaintenance::acquire(
        root.path(),
        fresh,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("the ledger's maintenance owner");
    if fresh {
        maintenance
            .initialize_empty(database)
            .expect("the empty ledger");
    }
    maintenance
        .open_writer(Arc::clone(database), WRITER.to_owned())
        .expect("the offline writer")
}

fn stored_releases() -> StoredReleases {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let (active, active_sources) = release_set(root.path(), "1.0.0", 'a');
    let (staged, staged_sources) = release_set(root.path(), "2.0.0", 'b');
    let database =
        Arc::new(RuntimeStateStore::open_database(root.path(), SALT).expect("the state database"));
    offline_ledger(&root, true, &database)
        .close()
        .expect("close the empty ledger");
    let state = RuntimeStateStore::from_database(database).expect("the runtime state");
    state
        .stage_release(active.clone(), &active_sources)
        .expect("stage the release before the baseline");
    let preview = state
        .preview_release_transition(ReleaseTransitionKind::Activate, active.release_id())
        .expect("its switch");
    state
        .commit_release_transition(&preview)
        .expect("switch to it before the baseline");
    drop(state);

    let host = start(&root, instance).expect("the start that freezes the baseline");
    host.stage_release_set(staged.clone(), &staged_sources)
        .expect("stage the next release");
    host.close().expect("close the host");
    StoredReleases {
        root,
        instance,
        staged: staged.release_id().to_owned(),
    }
}

/// Removes exactly one stored row of the closed root, as a change made outside the Runtime does.
fn remove_row(root: &TempDir, statement: &str) {
    let database =
        RuntimeDatabase::open_existing(root.path(), false).expect("the closed root's database");
    let connection = database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("its connection");
    connection
        .execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("an outside change checks no reference");
    let removed = connection.execute(statement, []).expect("remove the row");
    assert_eq!(removed, 1, "{statement}");
}

/// The root's start is refused with `code` on top, fatal, so actingd exits 2 by it; its next start,
/// nothing changed, is refused the same way.
fn assert_every_start_is_refused_fatally(stored: &StoredReleases, code: &str) {
    for which in ["the first start", "the next start, nothing changed"] {
        let error = match start(&stored.root, stored.instance) {
            Err(error) => error,
            Ok(host) => {
                host.close().expect("close the unexpected host");
                panic!("{which}: the root must be refused with {code}");
            }
        };
        let outcome = error.daemon_outcome();
        assert_eq!(outcome.code().as_str(), code, "{which}: {outcome}");
        assert_eq!(outcome.category(), Category::Fatal, "{which}: {outcome}");
        assert_eq!(outcome.category().exit_code(), 2, "{which}: {outcome}");
        // What actingd writes and the watchdog reads; an ill-formed outcome panics here.
        let envelope = serde_json::to_value(outcome.envelope(Detail::Full)).expect("the envelope");
        assert_eq!(envelope["code"], code, "{which}: {envelope}");
        assert_eq!(envelope["category"], "fatal", "{which}: {envelope}");
    }
}

#[test]
fn stored_a_a_release_pointer_without_its_history_is_fatal() {
    let stored = stored_releases();
    remove_row(
        &stored.root,
        "DELETE FROM release_pointer_history
         WHERE revision=(SELECT revision FROM release_pointer WHERE singleton=1)",
    );
    assert_every_start_is_refused_fatally(&stored, "release_pointer_history_missing");
}

#[test]
fn stored_b_a_state_document_without_its_history_is_fatal() {
    let stored = stored_releases();
    remove_row(
        &stored.root,
        "DELETE FROM state_document_history WHERE state_key='release.legacy.baseline'",
    );
    assert_every_start_is_refused_fatally(&stored, "state_document_history_missing");
}

#[test]
fn stored_c_a_frozen_release_member_without_its_projection_entry_is_fatal() {
    let stored = stored_releases();
    remove_row(
        &stored.root,
        "DELETE FROM projection_entries
         WHERE namespace='release.legacy.members.v1' AND entry_key GLOB 'generation.*'",
    );
    assert_every_start_is_refused_fatally(&stored, "release_baseline_members_missing");
}

/// The Runtime stopped between the durable intent of a release switch and its outcome: whether the
/// switch happened is in no record, and no start can tell.
#[test]
fn stored_d_a_release_switch_without_an_outcome_is_fatal() {
    let stored = stored_releases();
    let database = Arc::new(
        RuntimeStateStore::open_database(stored.root.path(), SALT).expect("the state database"),
    );
    let transition = RuntimeStateStore::from_database(Arc::clone(&database))
        .expect("the runtime state")
        .preview_release_transition(ReleaseTransitionKind::Activate, &stored.staged)
        .expect("the switch to the staged release")
        .data()
        .clone();
    let ledger = offline_ledger(&stored.root, false, &database);
    let events = RuntimeEvents::new(SALT, Arc::new(crate::SystemRuntimeClock::new()))
        .expect("runtime events");
    let intent = events
        .draft(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            events.system_links().expect("the switch's links"),
            ReleasePayloadDraft::transition_intent(transition, AuditInput::new()),
        )
        .and_then(|draft| events.sanitize(draft))
        .expect("the switch's intent");
    ledger.append(intent).expect("append the intent");
    ledger.close().expect("close the offline writer");
    drop(database);
    assert_every_start_is_refused_fatally(&stored, "release_transition_effect_unresolved");
}

/// The first start recorded the import of a root without a monitor journal. One that is there
/// afterwards is not the one the ledger names, and one past the import's bound is never read.
#[test]
fn stored_e_a_monitor_journal_other_than_the_imported_one_is_fatal() {
    let stored = stored_releases();
    let journal = stored.root.path().join(MONITOR_FILE_NAME);
    assert!(!journal.exists(), "the first start imported no journal");
    fs::write(&journal, b"").expect("a journal after the import");
    assert_every_start_is_refused_fatally(&stored, "monitor_import_source_conflict");
    OpenOptions::new()
        .write(true)
        .open(&journal)
        .and_then(|file| file.set_len(MAX_MONITOR_IMPORT_BYTES + 1))
        .expect("a journal past the bound");
    assert_every_start_is_refused_fatally(&stored, "monitor_journal_too_large");
}

/// A persisted pause without its reason: the start restores the pauses before it prepares any
/// instance, and records nothing over a fact it cannot read.
#[test]
fn stored_f_a_scheduling_pause_fact_that_cannot_be_read_is_fatal() {
    let stored = stored_releases();
    let host = start(&stored.root, stored.instance).expect("a start before the damage");
    host.record_runtime_fact_for_test(RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: "host.scheduling_pause".to_owned(),
        value: ContractFactValue::RecordList(vec![BTreeMap::from([(
            "scope".to_owned(),
            FactScalar::String("global".to_owned()),
        )])]),
        observed_at_unix_ms: unix_ms_now().expect("the clock"),
        source: OriginModule::Runtime,
        ttl_ms: None,
    })
    .expect("the damaged pause fact");
    host.close().expect("close the host");
    assert_every_start_is_refused_fatally(&stored, "scheduling_pause_fact_invalid");
}
