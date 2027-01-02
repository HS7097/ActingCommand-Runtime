// SPDX-License-Identifier: AGPL-3.0-only

// #285 S2: three commands of this crate that read a whole large ledger, each at its gate. Whether a
// command read the whole file is counted (`DatabaseOpenCounter`: what the calling thread opened and
// checked whole), and an index page no bounded read touches is damaged, so a check of the whole
// file could only fail.
//
// The owner unlock (contracts/actingd-unlock-owner.md, step 5), whose ledger opens as a start's:
// - `s2_an_unlock_of_a_long_history_checks_no_whole_file_and_gives_the_lock_back`: a history longer
//   than the tail the open authenticates, its owner in use. The checked open refuses this root, a
//   start is refused, and the unlock is done without a check of the whole file: one confirmed
//   close in the owner journal, one `owner.unlock` in the ledger, the lock free.
// - `s2_an_unlock_adds_one_record_and_the_next_start_takes_over`: a root a Runtime closed keeps
//   every record it had, gets that one, and the next start asks no process probe.
// - `s2_what_an_unlock_refuses_is_as_before_and_opens_no_ledger`: the four refusals, each with the
//   root untouched.
//
// `ledger-maintenance verify --full` (contracts/ledger-maintenance.md):
// - `s2_a_full_verify_over_the_limit_is_refused_before_the_file_is_read`.
//
// A signature match (contracts/diagnostic-signatures.md):
// - `s2_a_signature_match_refuses_a_large_input_before_it_reads_it`.

use super::gate_375_r3::{UNREAD_INDEX, damage_index_root_page};
use super::gate_ln_verify::{OWNER_JOURNAL, closed_root, files};
use super::instance_workers::closed_ledger_events;
use super::lean_scale::{formal_root, scale_instance_id};
use super::*;
use crate::owner::ScriptedProcessProbe;
use crate::{
    LedgerMaintenanceFailure, LedgerMaintenanceOperation, LedgerMaintenanceReceipt,
    LedgerMaintenanceRequest, OwnerUnlockFailure, OwnerUnlockReceipt,
};
use actingcommand_contract::{
    AuditInput, ClientPayload, CommandPayloadDraft, DiagnosticCode, DiagnosticSignatureDefinition,
    EventAction, EventDraft, EventLinksDraft, EventOrigin, OWNER_JOURNAL_SCHEMA, OwnerEpoch,
    OwnerResourceDisposition, OwnerUnlockActor, RuntimeSignatureMatchRequest, SignaturePageRequest,
};
use actingcommand_host_metrics::ProcessProbe;
use actingcommand_ledger::owner_journal::RuntimeOwnerRecord;
use actingcommand_ledger::{
    LedgerMaintenance, Sha256SecretFingerprinter, SyntheticInstance, SyntheticLedgerSpec,
    write_synthetic_ledger,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseOpenCounter, DatabaseOpens, MaintenanceLimits, RuntimeDatabase,
};

const ALIAS: &str = "node.a";
/// The previous owner's pid and the start its records name.
const OWNER_PID: u32 = 4_242;
const OWNER_STARTED_AT_UNIX_MS: u64 = 1_700_000_000_000;
const ACTOR: &str = "fixture-operator";
/// Longer than the 4,096 newest records the unlock's ledger open authenticates.
const LONG_HISTORY: u64 = 4_596;
/// The longest input a match reads, 512 MiB.
const MATCH_INPUT_LIMIT: u64 = 512 * 1024 * 1024;

/// A closed formal root with a synthetic history of `LONG_HISTORY` records.
fn long_history() -> TempDir {
    let root = TempDir::new().expect("tempdir");
    formal_root(root.path());
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the root's database");
    let spec = SyntheticLedgerSpec::new(
        LONG_HISTORY,
        vec![SyntheticInstance {
            alias: ALIAS.to_owned(),
            instance_id: scale_instance_id(),
        }],
    );
    let generated = write_synthetic_ledger(&database, &spec).expect("the synthetic ledger");
    assert_eq!(generated.records, LONG_HISTORY, "{generated:?}");
    root
}

fn start(root: &TempDir) -> RuntimeHostResult<RuntimeHost> {
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(
            ALIAS,
            scale_instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
}

/// The last record of the owner journal.
fn last_owner(root: &TempDir) -> RuntimeOwnerRecord {
    let journal = fs::read_to_string(root.path().join(OWNER_JOURNAL)).expect("the owner journal");
    serde_json::from_str(journal.lines().last().expect("a record")).expect("an owner record")
}

/// Appends to the owner journal the record of an owner that died with its resources in use.
fn die_in_use(root: &TempDir) -> OwnerEpoch {
    let journal = root.path().join(OWNER_JOURNAL);
    let revision = if journal.exists() {
        last_owner(root).revision + 1
    } else {
        1
    };
    let owner_epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let record = RuntimeOwnerRecord {
        schema_version: OWNER_JOURNAL_SCHEMA.to_owned(),
        revision,
        owner_epoch,
        pid: OWNER_PID,
        started_at_unix_ms: OWNER_STARTED_AT_UNIX_MS,
        active: true,
        active_instances: Vec::new(),
        closed_at_unix_ms: None,
        resource_disposition: Some(OwnerResourceDisposition::InUse),
        closed_by: None,
    };
    let mut line = serde_json::to_vec(&record).expect("owner record JSON");
    line.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(journal)
        .expect("open the owner journal")
        .write_all(&line)
        .expect("write the owner record");
    owner_epoch
}

/// A start while a process with the dead owner's pid runs is refused: only an unlock frees the root.
fn assert_start_refused(root: &TempDir) {
    let probe = ScriptedProcessProbe::install(ProcessProbe::Running {
        created_at_unix_ms: OWNER_STARTED_AT_UNIX_MS,
    });
    let Err(refused) = start(root) else {
        panic!("the start takes the owner over");
    };
    assert_eq!(refused.code(), "owner_resource_unconfirmed");
    assert_eq!(probe.probed(), [OWNER_PID]);
}

fn unlock(root: &TempDir, confirmed: bool) -> Result<OwnerUnlockReceipt, OwnerUnlockFailure> {
    RuntimeHost::unlock_owner(
        config(root),
        OwnerUnlockActor::new(ACTOR).expect("an actor"),
        confirmed,
    )
}

/// Asserts what a completed unlock of `epoch` leaves: its receipt, the confirmed close as the
/// journal's last record and a lock another process can take.
fn assert_unlocked(root: &TempDir, epoch: OwnerEpoch, before: u64, receipt: &OwnerUnlockReceipt) {
    assert_eq!(receipt.owner_epoch, epoch);
    assert_eq!(
        receipt.previous_resource_disposition,
        OwnerResourceDisposition::InUse
    );
    assert_eq!(receipt.revision, before + 1);
    let last = last_owner(root);
    assert_eq!((last.owner_epoch, last.revision), (epoch, before + 1));
    assert!(last.active, "no epoch is closed or opened");
    assert_eq!(
        last.resource_disposition,
        Some(OwnerResourceDisposition::ConfirmedClosed)
    );
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(OWNER_JOURNAL))
        .expect("open the owner journal")
        .try_lock()
        .expect("the owner lock was given back");
}

fn is_unlock(event: &PersistedEvent) -> bool {
    matches!(
        event.payload(),
        EventPayload::Client(ClientPayload::OwnerUnlock(_))
    )
}

/// The ledger's head and how many `owner.unlock` records it holds, read without a whole-file check.
fn head_and_unlocks(root: &TempDir) -> (u64, usize) {
    let deadline = MaintenanceLimits::default().deadline().expect("deadline");
    let read = GlobalLedger::open_selected(root.path(), &[EventType::CliCommand], deadline)
        .expect("a bounded read of the ledger");
    (
        read.head_sequence(),
        read.query(&EventQuery {
            event_type: Some(EventType::CliCommand),
            ..EventQuery::default()
        })
        .expect("the selected type")
        .iter()
        .filter(|event| is_unlock(event))
        .count(),
    )
}

#[test]
fn s2_an_unlock_of_a_long_history_checks_no_whole_file_and_gives_the_lock_back() {
    let root = long_history();
    let epoch = die_in_use(&root);
    damage_index_root_page(root.path(), UNREAD_INDEX);
    let (head, unlocks) = head_and_unlocks(&root);
    assert!(head >= LONG_HISTORY && unlocks == 0, "{head}, {unlocks}");

    // The open the unlock had: it checks the whole file, which refuses this one.
    let counter = DatabaseOpenCounter::start();
    let Err(checked) = RuntimeDatabase::open_existing(root.path(), false) else {
        panic!("the checked open refuses a damaged page");
    };
    assert_eq!(checked.code().as_str(), "state_database_corrupt");
    assert_eq!(counter.counts().whole_file_checks, 1);
    assert_start_refused(&root);

    let counter = DatabaseOpenCounter::start();
    let receipt = unlock(&root, true).unwrap_or_else(|failure| panic!("{}", failure.error));
    let counts = counter.counts();
    assert!(counts.opened > 0, "the ledger was opened on this thread");
    assert_eq!(counts.whole_file_checks, 0, "no check of the whole file");
    assert_unlocked(&root, epoch, 1, &receipt);
    assert_eq!(head_and_unlocks(&root), (head + 1, 1));
}

#[test]
fn s2_an_unlock_adds_one_record_and_the_next_start_takes_over() {
    let root = TempDir::new().expect("tempdir");
    start(&root)
        .unwrap_or_else(|error| panic!("{error}"))
        .close()
        .expect("close the runtime host");
    let before = closed_ledger_events(root.path());
    let epoch = die_in_use(&root);
    let revision = last_owner(&root).revision;
    assert_start_refused(&root);

    let receipt = unlock(&root, true).unwrap_or_else(|failure| panic!("{}", failure.error));
    assert_unlocked(&root, epoch, revision, &receipt);
    let after = closed_ledger_events(root.path());
    let [kept @ .., added] = after.as_slice() else {
        panic!("an empty ledger");
    };
    assert!(kept == before.as_slice(), "every record as it was");
    assert!(is_unlock(added), "and one owner.unlock");
    let added = serde_json::to_string(added).expect("the record's JSON");
    assert!(added.contains(ACTOR), "{added}");

    let probe = ScriptedProcessProbe::install(ProcessProbe::Running {
        created_at_unix_ms: OWNER_STARTED_AT_UNIX_MS,
    });
    let host = start(&root).unwrap_or_else(|error| panic!("the next start: {error}"));
    assert!(probe.probed().is_empty(), "a confirmed close asks no probe");
    drop(probe);
    assert!(host.owner_released_by_exit().is_none());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the runtime host");
}

#[test]
fn s2_what_an_unlock_refuses_is_as_before_and_opens_no_ledger() {
    /// Refused with `code`, nothing written and no state database opened.
    fn assert_refused(root: &TempDir, confirmed: bool, held: bool, code: &str) {
        let before = files(root.path());
        // The lock keeps others from reading the journal too, so it is taken after that read.
        let lock = held.then(|| {
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .open(root.path().join(OWNER_JOURNAL))
                .expect("open the owner journal");
            lock.try_lock().expect("hold the owner lock");
            lock
        });
        let counter = DatabaseOpenCounter::start();
        let failure = unlock(root, confirmed).expect_err(code);
        assert_eq!(counter.counts(), DatabaseOpens::default(), "{code}");
        drop(lock);
        assert_eq!(failure.error.code(), code);
        assert_eq!(failure.stage.as_str(), "unlock_owner_file", "{code}");
        assert!(!failure.journal_appended, "{code}");
        assert!(files(root.path()) == before, "{code}: nothing changes");
    }

    let no_journal = TempDir::new().expect("tempdir");
    formal_root(no_journal.path());
    assert_refused(&no_journal, true, false, "owner_unlock_not_required");

    let root = closed_root();
    assert_refused(&root, true, false, "owner_unlock_not_required");
    die_in_use(&root);
    assert_refused(&root, false, false, "owner_unlock_confirmation_missing");
    assert_refused(&root, true, true, "owner_unlock_daemon_active");
    unlock(&root, true).unwrap_or_else(|failure| panic!("{}", failure.error));
    assert_refused(&root, true, false, "owner_unlock_not_required");
}

/// `ledger-maintenance verify` of `root` with these flags, at a whole-read limit of `limit_bytes`.
fn verify(
    root: &TempDir,
    full: bool,
    frame_query: bool,
    limit_bytes: u64,
) -> Result<LedgerMaintenanceReceipt, LedgerMaintenanceFailure> {
    RuntimeHost::maintain_ledger(
        config(root).with_full_verify_limit_bytes_for_test(limit_bytes),
        LedgerMaintenanceRequest {
            operation: LedgerMaintenanceOperation::Verify,
            backup: None,
            target: None,
            artifact_root: None,
            limits: MaintenanceLimits::default(),
            frame_query,
            full,
        },
    )
}

/// The bytes of the root's state database and its write-ahead log.
fn database_bytes(root: &TempDir) -> u64 {
    [DATABASE_FILE.to_owned(), format!("{DATABASE_FILE}-wal")]
        .iter()
        .filter_map(|name| fs::metadata(root.path().join(name)).ok())
        .map(|metadata| metadata.len())
        .sum()
}

#[test]
fn s2_a_full_verify_over_the_limit_is_refused_before_the_file_is_read() {
    let sound = closed_root();
    let bounded = verify(&sound, false, false, 1).expect("the default asks for no whole read");
    assert_eq!(bounded.status, "verified-sqlite-bounded");
    let complete = verify(&sound, true, false, database_bytes(&sound)).expect("as long as allowed");
    assert_eq!(complete.status, "verified-sqlite");

    let damaged = closed_root();
    damage_index_root_page(damaged.path(), UNREAD_INDEX);
    for (flags, full, frame_query) in [("--full", true, false), ("--frame-query", false, true)] {
        let bytes = database_bytes(&damaged);
        let counter = DatabaseOpenCounter::start();
        let refused = verify(&damaged, full, frame_query, bytes - 1).expect_err(flags);
        assert_eq!(
            counter.counts().whole_file_checks,
            0,
            "{flags}: the file was not read"
        );
        let outcome = refused.outcome();
        assert_eq!(
            outcome.code().as_str(),
            "state_database_whole_read_too_large",
            "{flags}: {refused}"
        );
        for (name, value) in [("actual_bytes", bytes), ("limit_bytes", bytes - 1)] {
            assert_eq!(
                outcome.value(name),
                Some(&serde_json::json!(value)),
                "{flags}: {outcome}"
            );
        }
        assert!(
            refused.to_string().contains("verify --structure"),
            "{flags}: {refused}"
        );

        // As long as allowed: the whole file is checked, and the damage found.
        let counter = DatabaseOpenCounter::start();
        let checked = verify(&damaged, full, frame_query, bytes).expect_err(flags);
        assert_eq!(counter.counts().whole_file_checks, 1, "{flags}");
        assert_eq!(
            checked.outcome().code().as_str(),
            "state_database_corrupt",
            "{flags}: {checked}"
        );
    }
}

/// A closed root whose ledger holds one rejected command.
fn rejected_command(ids: &IdentifierIssuer) -> TempDir {
    const SALT: &[u8] = b"s2-signature-input";
    let root = TempDir::new().expect("tempdir");
    let database =
        Arc::new(RuntimeStateStore::open_database(root.path(), SALT).expect("the input database"));
    let limits = MaintenanceLimits::default();
    let maintenance = LedgerMaintenance::acquire(
        root.path(),
        true,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("the input's ledger locks");
    maintenance
        .initialize_empty(&database)
        .expect("the input's ledger");
    let input = maintenance
        .open_writer(database, "signature-source".to_owned())
        .expect("the input's writer");
    input
        .append(
            EventDraft::new(
                ids.mint_event_id().expect("event id"),
                1,
                EventSeverity::Error,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default(),
                CommandPayloadDraft::rejected(
                    EventAction::RuntimeStart,
                    DiagnosticCode::CommandRejected,
                    EffectDisposition::NotPerformed,
                    AuditInput::new(),
                )
                .into(),
            )
            .sanitize(&Sha256SecretFingerprinter::new(SALT).expect("fingerprinter"))
            .expect("a sanitized event"),
        )
        .expect("append the rejected command");
    input.close().expect("close the input's ledger");
    root
}

#[test]
fn s2_a_signature_match_refuses_a_large_input_before_it_reads_it() {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let input = rejected_command(&ids);
    let root = TempDir::new().expect("tempdir");
    let host = host_with_state(&root, ALIAS, Arc::new(FakeState::default()));
    let send = |operation| {
        let request = RuntimeRequest::new(
            ids.mint_request_id().expect("request id"),
            ids.mint_correlation_id().expect("correlation id"),
            None,
            EventActor::Lab,
            EventSource::Lab,
            unix_ms_now().expect("wall clock"),
            operation,
        )
        .expect("a request");
        host.process_request_for_test(&request, ConnectionId::new(285).expect("connection"))
            .expect("a receipt")
    };
    let registered = send(RuntimeOperation::RegisterDiagnosticSignature {
        definition: Box::new(DiagnosticSignatureDefinition {
            signature_id: "command_rejection".into(),
            version: 1,
            origin_module: OriginModule::Runtime,
            diagnostic_code: DiagnosticCode::CommandRejected,
            event_type: EventType::CommandRejected,
            minimum_severity: EventSeverity::Error,
            lifecycle: None,
        }),
    });
    let Some(RuntimeResult::SignatureRegistered { registration }) = registered.result() else {
        panic!("a registration, not {registered:?}");
    };
    let catalog_through = registration.sequence;
    let match_input = || {
        let counter = DatabaseOpenCounter::start();
        let receipt = send(RuntimeOperation::MatchDiagnosticSignatures {
            request: Box::new(RuntimeSignatureMatchRequest {
                input_state_root: input.path().to_str().expect("a UTF-8 path").into(),
                input_through: 1,
                catalog_through,
                page: SignaturePageRequest::default(),
            }),
        });
        (receipt, counter.counts())
    };
    let resize = |bytes: u64| {
        OpenOptions::new()
            .write(true)
            .open(input.path().join(DATABASE_FILE))
            .expect("open the input's file")
            .set_len(bytes)
            .expect("resize the input's file");
    };
    let bytes = fs::metadata(input.path().join(DATABASE_FILE))
        .expect("the input's file")
        .len();

    resize(MATCH_INPUT_LIMIT + 1);
    // Twice: whatever the Runtime opens once of its own is open at the second.
    let (first, _) = match_input();
    assert_eq!(first.state(), RuntimeReceiptState::Denied, "{first:?}");
    let (refused, opens) = match_input();
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    let outcome = refused.outcome();
    assert_eq!(
        outcome.code().as_str(),
        "state_database_whole_read_too_large",
        "{outcome}"
    );
    for (name, value) in [
        ("actual_bytes", MATCH_INPUT_LIMIT + 1),
        ("limit_bytes", MATCH_INPUT_LIMIT),
    ] {
        assert_eq!(
            outcome.value(name),
            Some(&serde_json::json!(value)),
            "{outcome}"
        );
    }
    assert_eq!(opens.whole_file_checks, 0, "the input was not read");
    let matched = || {
        host.query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::SignatureMatched),
            ..EventQuery::default()
        })
        .expect("ledger events")
        .len()
    };
    assert_eq!(matched(), 0, "no match is recorded");
    assert!(host.fatal_error().expect("runtime health").is_none());

    // The same input at its own length is matched as before.
    resize(bytes);
    let (completed, read) = match_input();
    assert_eq!(
        completed.state(),
        RuntimeReceiptState::Completed,
        "{completed:?}"
    );
    let Some(RuntimeResult::SignaturesMatched { page }) = completed.result() else {
        panic!("a matched page");
    };
    assert_eq!(page.matched_count, 1);
    assert_eq!(matched(), 1);
    assert_eq!(read.whole_file_checks, 1, "a small input is checked whole");
    assert!(
        opens.opened < read.opened,
        "the refused match opened no input: {opens:?}, {read:?}"
    );
    host.close().expect("close the runtime host");
}
