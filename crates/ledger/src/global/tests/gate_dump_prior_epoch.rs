// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.195 (`contracts/ledger-observer.md` §9.3, §9.4): a start that gives up while it writes a
// record closing the owner before it (the owner's import or a close of one of its scopes) leaves that
// record in its dump, and the next start imports it. Before, every start refused such a dump with
// `prior_epoch_close_admission_conflict`, the dump stayed, and no start got past it.
// - DPE1: a dump that holds the import alone: it goes in as it was drafted, the dump is deleted, the
//   next start goes on with the closes by that import, and the start after it imports nothing. Red
//   before: the next start is refused.
// - DPE2: the import behind two records captured while it was being written: it goes in third and seals
//   the prefix at its place, all else as drafted, also when a start before wrote those two and gave up
//   at the import. Red before: the same refusal; with the guard alone lifted,
//   `prior_epoch_import_prefix_conflict`.
// - DPE3: a scope close behind two such records goes in unchanged, by the import committed before it,
//   and the next start closes the other scope only. Red before: the same refusal.
// - DPE4: a record that says word for word what the writer's own says, but that another drafter
//   appended, is not marked as the writer's own and is refused as before; the dump stays as it was.
// - DPE5: a dump changed by a hand that writes its hashes anew is refused, each change by the code of
//   what does not fit, and stays as it was: the mark taken off, another owner in the header, in the
//   header and the record, a prefix beyond the ledger's or in the prior owner's own epoch, another end
//   of that epoch, another prior owner. None of it is in the ledger: the dump as it was written is
//   then imported whole.
// - DPE6: a dump that was moved away for another start and put back after it, with a record ahead of the
//   import that names its writer: that record makes the writer the ledger's latest owner again, and the
//   import goes in behind it with the prefix at its place. (What the start after closes is not asserted.)
// - DPE7: the same without such a record: refused, twice, and the dump stays. With the dump moved away
//   again a start comes up; the records ahead of the import are in its ledger, the import and the
//   ledger's failure after it are not.
//
// Every refusal here names the dump in its values, and `prior_epoch_close_admission_conflict` why.
//
// Every dump here is written by a real start of the formal SQLite writer whose write gives up, and
// every import is a real open. Each start reads the empty native owner journal, so the prior owner's
// close is unproven; it left two runs open.

use super::gate_383_ao1::{Dump, GATE_WAIT, Root, after, draft, epoch, reports};
use crate::codes::PriorEpochRefusal;
use crate::global::retention::RetentionIndex;
use crate::global::{GlobalLedger, GlobalLedgerError, Sha256SecretFingerprinter};
use crate::owner_journal::RuntimeOwnerJournal;
use crate::{LedgerCode, PersistedEvent, WriterStallGate};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, EventAction, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayload,
    EventPayloadDraft, EventSeverity, EventSource, EventType, IdentifierIssuer, OriginModule,
    OwnerEpoch, PriorEpochCloseBasis, PriorEpochCloseFact, PriorEpochOwnerImport,
    RuntimeLifecyclePhase, RuntimePayload, RuntimePayloadDraft, SanitizedEventDraft,
    TaskPayloadDraft, TerminalEvent, UnprovenReason,
};
use actingcommand_runtime_database::MaintenanceLimits;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::sync::mpsc;
use std::thread;

// The fingerprint salt (a neutral fixture word), the records' time, and the attempts of one write.
const SALT: &[u8] = b"ledger-dump-prior-epoch-fixture";
const AT_MS: u64 = 1_752_147_200_000;
const ATTEMPTS: u32 = 2;

fn record(
    ids: &IdentifierIssuer,
    module: OriginModule,
    links: EventLinksDraft,
    payload: EventPayloadDraft,
) -> SanitizedEventDraft {
    EventDraft::new(
        ids.mint_event_id().expect("event id"),
        AT_MS,
        EventSeverity::Info,
        EventOrigin::new(EventSource::Runtime, module, EventActor::Runtime),
        links,
        payload,
    )
    .sanitize(&Sha256SecretFingerprinter::new(SALT).expect("salt"))
    .expect("a fixture record")
}

// A record of `owner`'s start that names it.
fn owner_record(ids: &IdentifierIssuer, owner: OwnerEpoch) -> SanitizedEventDraft {
    let payload = RuntimePayloadDraft::lifecycle_observed(
        owner,
        RuntimeLifecyclePhase::ShutdownRequested,
        AuditInput::new(),
    );
    record(
        ids,
        OriginModule::Runtime,
        EventLinksDraft::default(),
        payload.into(),
    )
}

// The first record of `owner`'s start.
fn name_owner(ledger: &GlobalLedger, ids: &IdentifierIssuer, owner: OwnerEpoch) {
    ledger
        .append(owner_record(ids, owner))
        .expect("the first owner record");
}

// A run's first record; nothing closes the run.
fn open_run(ledger: &GlobalLedger, ids: &IdentifierIssuer) {
    let links = EventLinksDraft::default()
        .with_instance_id(ids.mint_instance_id().expect("instance"))
        .with_request_id(ids.mint_request_id().expect("request"))
        .with_correlation_id(ids.mint_correlation_id().expect("correlation"))
        .with_task_id(ids.mint_task_id().expect("task"))
        .with_run_id(ids.mint_run_id().expect("run"));
    let payload = TaskPayloadDraft::started(EventAction::RuntimeTaskRun, AuditInput::new());
    ledger
        .append(record(ids, OriginModule::Runtime, links, payload.into()))
        .expect("an open run");
}

fn empty_journal() -> RuntimeOwnerJournal {
    let mut file = tempfile::tempfile().expect("an empty owner journal");
    RuntimeOwnerJournal::read_locked(&mut file)
        .unwrap_or_else(|error| panic!("the empty owner journal reads: {}", error.code.as_str()))
}

fn reconcile(ledger: &GlobalLedger, owner: OwnerEpoch) -> Result<(), GlobalLedgerError> {
    let deadline = MaintenanceLimits::default()
        .deadline()
        .expect("the reconcile's deadline");
    ledger.reconcile_prior_epoch_closes(owner, empty_journal(), deadline)
}

// The prior-epoch fact of `payload` and the owner that wrote it.
fn closing(payload: &EventPayload) -> Option<(OwnerEpoch, &PriorEpochCloseFact)> {
    match payload {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) => payload
            .prior_epoch_close()
            .map(|fact| (payload.owner_epoch(), fact)),
        _ => None,
    }
}

fn dumped_fact(record: &Value) -> PriorEpochCloseFact {
    let payload = serde_json::from_value::<EventPayload>(record["draft"]["payload"].clone())
        .expect("a dumped payload");
    let (_, fact) = closing(&payload).expect("a record closing a prior owner");
    fact.clone()
}

fn dumped_import(record: &Value) -> PriorEpochOwnerImport {
    match dumped_fact(record) {
        PriorEpochCloseFact::OwnerImported(import) => import,
        PriorEpochCloseFact::ScopeClosed(_) => panic!("the import of the prior owner"),
    }
}

fn id(record: &PersistedEvent) -> Value {
    json!(record.event_id())
}

fn count(records: &[PersistedEvent], event_type: EventType) -> usize {
    records
        .iter()
        .filter(|record| record.event_type() == event_type)
        .count()
}

// `record` is the dumped one with `fact`: its id, time, origin and links are the dump's.
fn assert_written(record: &PersistedEvent, dumped: &Value, fact: &PriorEpochCloseFact) {
    let draft = &dumped["draft"];
    assert_eq!(id(record), draft["event_id"]);
    assert_eq!(
        json!(record.timestamp_unix_ms()),
        draft["timestamp_unix_ms"]
    );
    assert_eq!(json!(record.origin()), draft["origin"]);
    assert_eq!(json!(record.links()), draft["links"]);
    let (_, written) = closing(record.payload()).expect("a record closing a prior owner");
    assert_eq!(written, fact);
}

// What the drafters of the records captured meanwhile know: the identifiers, the prior owner, the
// owner of the start that gives up and the ledger's head.
struct Meanwhile<'a> {
    ids: &'a IdentifierIssuer,
    closed: OwnerEpoch,
    writer: OwnerEpoch,
    head: u64,
}

fn nothing(_: &Meanwhile<'_>) -> Vec<SanitizedEventDraft> {
    Vec::new()
}

fn two_records(meanwhile: &Meanwhile<'_>) -> Vec<SanitizedEventDraft> {
    vec![draft(meanwhile.ids), draft(meanwhile.ids)]
}

fn a_record_of_the_writer(meanwhile: &Meanwhile<'_>) -> Vec<SanitizedEventDraft> {
    vec![owner_record(meanwhile.ids, meanwhile.writer)]
}

// What the start of `writer` left that gave up while it wrote a record closing `closed`.
struct Failed {
    root: Root,
    ids: IdentifierIssuer,
    closed: OwnerEpoch,
    writer: OwnerEpoch,
    // The ledger's head before the dump is imported.
    head: u64,
    dump: Dump,
    text: String,
}

impl Failed {
    // The first `passing` of the start's records closing `closed` commit and the next one gives up;
    // `captured` are the records appended while the first is being written.
    fn new(
        passing: usize,
        captured: impl FnOnce(&Meanwhile<'_>) -> Vec<SanitizedEventDraft>,
    ) -> Self {
        let root = Root::new();
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let (closed, writer) = (epoch(), epoch());
        let (ledger, _) = Self::start(&root, &ids, closed);
        open_run(&ledger, &ids);
        open_run(&ledger, &ids);
        ledger.close().expect("the prior owner's writer closes");

        let (ledger, stops) = Self::start(&root, &ids, writer);
        let head = ledger.latest_sequence().expect("head");
        let captured = captured(&Meanwhile {
            ids: &ids,
            closed,
            writer,
            head,
        });
        let behind = captured.len();
        let faults = root.faults();
        let stall = WriterStallGate::arm(&root.state_root()).expect("writer stall gate");
        thread::scope(|scope| {
            let reconciling = scope.spawn(|| reconcile(&ledger, writer));
            assert!(
                stall.wait_held_commit(GATE_WAIT),
                "the first record closing the prior owner is held in its write"
            );
            for draft in captured {
                ledger.append_deferred(draft).expect("captured meanwhile");
            }
            faults.pass_first(passing);
            faults.fail_writes(ATTEMPTS as usize);
            stall.release();
            let gave_up = reconciling
                .join()
                .expect("the reconcile's thread")
                .expect_err("the write gives up");
            assert_eq!(gave_up.code(), LedgerCode::LedgerWriteFailed.as_str());
        });
        let stop = stops.recv_timeout(GATE_WAIT).expect("the writer stops");
        assert!(stop.is(LedgerCode::LedgerWriteFailed));
        assert!(ledger.close().is_err(), "the writer ended with its failure");
        drop(faults);

        let dump = Dump::read(&root.dump_path());
        let marked = dump
            .records
            .iter()
            .map(|record| record.get("own").cloned())
            .collect::<Vec<_>>();
        let mut expected = vec![None; behind + 2];
        expected[behind] = Some(json!(true));
        assert_eq!(
            marked, expected,
            "the captured records, then the writer's own, marked so, then the ledger's failure"
        );
        let text = fs::read_to_string(root.dump_path()).expect("the dump");
        Self {
            root,
            ids,
            closed,
            writer,
            head: head + passing as u64,
            dump,
            text,
        }
    }

    // A start of `owner` through its first owner record, and what its writer says when it stops.
    fn start(
        root: &Root,
        ids: &IdentifierIssuer,
        owner: OwnerEpoch,
    ) -> (GlobalLedger, mpsc::Receiver<Outcome>) {
        let (reports, stops) = reports();
        let ledger = root
            .open(root.plan_of(owner, ATTEMPTS, &reports))
            .expect("the writer opens");
        name_owner(&ledger, ids, owner);
        (ledger, stops)
    }

    // The writer open of a next start, which imports the dump.
    fn open(&self, owner: OwnerEpoch) -> Result<GlobalLedger, GlobalLedgerError> {
        self.root
            .open(self.root.plan_of(owner, ATTEMPTS, &reports().0))
    }

    // The dump's record the writer was writing itself.
    fn own(&self) -> &Value {
        &self.dump.records[self.dump.records.len() - 2]
    }

    fn assert_dump_is(&self, text: &str) {
        assert_eq!(
            fs::read_to_string(self.root.dump_path()).expect("the dump stays"),
            text,
            "the dump is as it was"
        );
    }

    // A start refuses the dump, whose text is `text`, with `code`, the dump's path and, for
    // `prior_epoch_close_admission_conflict` alone, `why`; the dump stays as it was.
    fn assert_refused(
        &self,
        what: &str,
        text: &str,
        code: LedgerCode,
        why: Option<PriorEpochRefusal>,
    ) {
        let refused = self.open(epoch()).expect_err(what);
        assert_eq!(refused.code(), code.as_str(), "{what}");
        let values = refused.outcome_values().expect("the refusal's values");
        assert!(values.is(code), "{what}");
        let path = json!(self.root.dump_path().to_string_lossy());
        assert_eq!(values.value("path"), Some(&path), "{what}");
        let why = why.map(|why| json!(why.as_str()));
        assert_eq!(values.value("prior_epoch_refusal"), why.as_ref(), "{what}");
        self.assert_dump_is(text);
    }

    // A whole start of another owner that does not see the dump, moved away for it and put back
    // after it; the ledger's records at its end.
    fn start_without_the_dump(&self) -> Vec<PersistedEvent> {
        let aside = self.root.dump_path().with_extension("aside");
        fs::rename(self.root.dump_path(), &aside).expect("the dump is moved away");
        let owner = epoch();
        let (ledger, _stops) = Self::start(&self.root, &self.ids, owner);
        reconcile(&ledger, owner).expect("the reconcile of that start");
        let records = after(&ledger, 0);
        ledger.close().expect("close");
        fs::rename(&aside, self.root.dump_path()).expect("the dump is put back");
        records
    }

    // The start of `next`, open with the dump imported, goes on: the whole ledger replays, the prior
    // owner has the one import of the start that gave up, at its place, and its reconcile closes
    // what is left of the two runs by it. The start after it finds no dump and adds nothing.
    fn assert_goes_on(&self, ledger: GlobalLedger, next: OwnerEpoch) {
        assert!(!self.root.dump_path().exists(), "the dump is deleted");
        name_owner(&ledger, &self.ids, next);
        reconcile(&ledger, next).expect("the next start's reconcile goes on");
        let records = after(&ledger, 0);
        RetentionIndex::from_events(&records).expect("every record replays");
        let mut imports = Vec::new();
        let mut closes = Vec::new();
        for record in &records {
            match closing(record.payload()) {
                Some((writer, PriorEpochCloseFact::OwnerImported(import)))
                    if import.evidence.subject == self.closed =>
                {
                    let place = TerminalEvent {
                        sequence: record.sequence(),
                        event_id: *record.event_id(),
                    };
                    imports.push((place, writer, import));
                }
                Some((_, PriorEpochCloseFact::ScopeClosed(close)))
                    if close.subject.owner == self.closed =>
                {
                    closes.push(close);
                }
                _ => {}
            }
        }
        assert_eq!(imports.len(), 1, "one import of the prior owner");
        let (place, writer, import) = imports[0];
        assert_eq!(writer, self.writer, "of the start that gave up");
        assert_eq!(import.through_sequence + 1, place.sequence);
        assert_eq!(closes.len(), 2, "each run left open is closed once");
        assert!(closes.iter().all(|close| {
            close.proof == place && close.through_sequence == import.through_sequence
        }));
        assert_eq!(count(&records, EventType::LedgerDumpImported), 1);
        ledger.close().expect("close");
        self.assert_imported_once();
    }

    // The start after the one that imported the dump finds none and adds nothing of it.
    fn assert_imported_once(&self) {
        let again = self.open(epoch()).expect("the start after it");
        let records = after(&again, 0);
        let own = &self.own()["draft"]["event_id"];
        assert_eq!(
            records.iter().filter(|record| id(record) == *own).count(),
            1,
            "the dumped record is in the ledger once"
        );
        assert_eq!(count(&records, EventType::LedgerDumpImported), 1);
        again.close().expect("close");
    }

    // The dump with its header changed by `header` and the writer's own record by `own`, every hash
    // written anew.
    fn altered(&self, header: impl FnOnce(&mut Value), own: impl Fn(&mut Value)) -> String {
        let mut lines = self
            .text
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a JSON line"));
        let mut first = lines.next().expect("a header");
        header(&mut first);
        let mut text = format!("{first}\n");
        let mut hash = Sha256::new();
        for mut line in lines {
            if line.get("trailer").is_some() {
                line["trailer"]["lines_sha256"] = json!(format!("{:x}", hash.clone().finalize()));
                text.push_str(&format!("{line}\n"));
                continue;
            }
            let record = &mut line["record"];
            if record.get("own").is_some() {
                own(record);
            }
            let record = record.to_string();
            let sha256 = format!("{:x}", Sha256::digest(record.as_bytes()));
            let line = format!("{{\"record\":{record},\"sha256\":\"{sha256}\"}}\n");
            hash.update(line.as_bytes());
            text.push_str(&line);
        }
        text
    }
}

// Sets every member `key` within `value` to `to`.
fn set(value: &mut Value, key: &str, to: &Value) {
    match value {
        Value::Object(members) => {
            for (name, member) in members.iter_mut() {
                if name == key {
                    *member = to.clone();
                } else {
                    set(member, key, to);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                set(item, key, to);
            }
        }
        _ => {}
    }
}

#[test]
fn dpe_1_a_start_imports_the_owner_import_an_earlier_start_gave_up_on() {
    let failed = Failed::new(0, nothing);
    let next = epoch();
    let ledger = failed.open(next).expect("the next start imports the dump");
    let records = after(&ledger, failed.head);
    assert_written(&records[0], failed.own(), &dumped_fact(failed.own()));
    assert_eq!(records[1].event_type(), EventType::RuntimeFailed);
    assert_eq!(records[2].event_type(), EventType::LedgerDumpImported);
    failed.assert_goes_on(ledger, next);
}

#[test]
fn dpe_2_an_owner_import_behind_other_records_of_the_dump_seals_the_prefix_at_its_place() {
    for cut_short in [false, true] {
        let failed = Failed::new(0, two_records);
        let dumped = dumped_import(failed.own());
        assert_eq!(dumped.through_sequence, failed.head);
        if cut_short {
            // A start imports the two records before it and gives up at the import itself.
            let faults = failed.root.faults();
            faults.pass_first(2);
            faults.fail_writes(ATTEMPTS as usize);
            let refused = failed.open(epoch()).expect_err("the import cannot write");
            assert_eq!(refused.code(), LedgerCode::LedgerWriteFailed.as_str());
            failed.assert_dump_is(&failed.text);
        }
        let next = epoch();
        let ledger = failed.open(next).expect("the next start imports the dump");
        let records = after(&ledger, failed.head);
        for (record, dumped) in records.iter().zip(&failed.dump.records) {
            assert_eq!(id(record), dumped["draft"]["event_id"], "in capture order");
        }
        assert_written(
            &records[2],
            failed.own(),
            &PriorEpochCloseFact::OwnerImported(PriorEpochOwnerImport {
                through_sequence: failed.head + 2,
                ..dumped
            }),
        );
        failed.assert_goes_on(ledger, next);
    }
}

#[test]
fn dpe_3_a_scope_close_behind_other_records_of_the_dump_is_imported_unchanged() {
    let failed = Failed::new(1, two_records);
    let dumped = dumped_fact(failed.own());
    assert!(matches!(dumped, PriorEpochCloseFact::ScopeClosed(_)));
    let next = epoch();
    let ledger = failed.open(next).expect("the next start imports the dump");
    assert_written(&after(&ledger, failed.head)[2], failed.own(), &dumped);
    failed.assert_goes_on(ledger, next);
}

#[test]
fn dpe_4_the_same_record_of_another_drafter_is_refused_and_the_dump_stays() {
    // What the start itself writes, drafted by somebody else and appended as any record is.
    let failed = Failed::new(0, |meanwhile| {
        let ids = meanwhile.ids;
        let import = PriorEpochOwnerImport {
            evidence: empty_journal().observation(meanwhile.closed),
            basis: PriorEpochCloseBasis::Unproven {
                reason: UnprovenReason::ProofMissing,
            },
            through_sequence: meanwhile.head,
            scope_upper_sequence: meanwhile.head - 1,
        };
        let links = EventLinksDraft::default()
            .with_request_id(ids.mint_request_id().expect("request"))
            .with_correlation_id(ids.mint_correlation_id().expect("correlation"))
            .with_action_id(ids.mint_action_id().expect("action"));
        let payload = RuntimePayloadDraft::prior_epoch_close(
            meanwhile.writer,
            PriorEpochCloseFact::OwnerImported(import),
        );
        vec![record(
            ids,
            OriginModule::GlobalLedger,
            links,
            payload.into(),
        )]
    });
    let foreign = &failed.dump.records[0];
    assert_eq!(dumped_fact(foreign), dumped_fact(failed.own()));
    assert_eq!(foreign["draft"]["origin"], failed.own()["draft"]["origin"]);
    for _ in 0..2 {
        failed.assert_refused(
            "a record another drafter made",
            &failed.text,
            LedgerCode::PriorEpochCloseAdmissionConflict,
            Some(PriorEpochRefusal::NotMarkedOwn),
        );
    }
}

#[test]
fn dpe_5_a_changed_dump_is_refused_by_what_does_not_fit_and_stays() {
    let failed = Failed::new(0, nothing);
    let dumped = dumped_import(failed.own());
    let other = json!(epoch());
    let as_written = |_: &mut Value| {};
    let changed =
        |key: &'static str, to: Value| failed.altered(as_written, move |own| set(own, key, &to));
    // Why `prior_epoch_close_admission_conflict`; `None` is `prior_epoch_import_prefix_conflict`.
    let changes = [
        (
            "the mark taken off",
            failed.altered(as_written, |own| {
                own.as_object_mut().expect("a record").remove("own");
            }),
            Some(PriorEpochRefusal::NotMarkedOwn),
        ),
        (
            "another owner in the header",
            failed.altered(|header| set(header, "owner_epoch", &other), as_written),
            Some(PriorEpochRefusal::DumpOwnerDiffers),
        ),
        (
            "another owner in the header and the record",
            failed.altered(
                |header| set(header, "owner_epoch", &other),
                |own| set(own, "owner_epoch", &other),
            ),
            Some(PriorEpochRefusal::WriterNotLatest),
        ),
        (
            "a prefix beyond the ledger's",
            changed("through_sequence", json!(dumped.through_sequence + 1)),
            None,
        ),
        (
            "a prefix in the prior owner's epoch",
            changed("through_sequence", json!(dumped.scope_upper_sequence)),
            None,
        ),
        (
            "another end of the prior owner's epoch",
            changed(
                "scope_upper_sequence",
                json!(dumped.scope_upper_sequence - 1),
            ),
            None,
        ),
        (
            "another prior owner",
            changed("subject", other.clone()),
            None,
        ),
    ];
    for (change, text, why) in &changes {
        assert_ne!(*text, failed.text, "{change}");
        fs::write(failed.root.dump_path(), text).expect("the changed dump");
        let code = match why {
            Some(_) => LedgerCode::PriorEpochCloseAdmissionConflict,
            None => LedgerCode::PriorEpochImportPrefixConflict,
        };
        failed.assert_refused(change, text, code, *why);
    }

    fs::write(failed.root.dump_path(), &failed.text).expect("the dump as it was written");
    let next = epoch();
    let ledger = failed.open(next).expect("the dump as it was written");
    let records = after(&ledger, failed.head);
    let outcome = records[2]
        .payload()
        .outcome()
        .expect("the import's outcome");
    assert_eq!(outcome.value("count"), Some(&json!(2)));
    assert_eq!(outcome.value("duplicate_count"), Some(&json!(0)));
    failed.assert_goes_on(ledger, next);
}

#[test]
fn dpe_6_after_another_start_the_owner_import_goes_in_behind_a_record_of_its_writer() {
    let failed = Failed::new(0, a_record_of_the_writer);
    failed.start_without_the_dump();
    let next = epoch();
    let ledger = failed.open(next).expect("the next start imports the dump");
    let records = after(&ledger, 0);
    let place = |dumped: &Value| {
        records
            .iter()
            .position(|record| id(record) == dumped["draft"]["event_id"])
            .expect("a dumped record in the ledger")
    };
    let import = place(failed.own());
    assert_eq!(
        import,
        place(&failed.dump.records[0]) + 1,
        "right behind the record that names its writer"
    );
    let dumped = dumped_import(failed.own());
    let through_sequence = records[import].sequence() - 1;
    assert!(
        through_sequence > dumped.through_sequence,
        "the other start's records are in between"
    );
    assert_written(
        &records[import],
        failed.own(),
        &PriorEpochCloseFact::OwnerImported(PriorEpochOwnerImport {
            through_sequence,
            ..dumped
        }),
    );
    assert!(!failed.root.dump_path().exists(), "the dump is deleted");
    name_owner(&ledger, &failed.ids, next);
    reconcile(&ledger, next).expect("the next start's reconcile goes on");
    RetentionIndex::from_events(&after(&ledger, 0)).expect("every record replays");
    ledger.close().expect("close");
    failed.assert_imported_once();
}

#[test]
fn dpe_7_after_another_start_a_dump_without_such_a_record_is_refused_and_stays() {
    let failed = Failed::new(0, two_records);
    failed.start_without_the_dump();
    for _ in 0..2 {
        failed.assert_refused(
            "a record whose writer another start followed",
            &failed.text,
            LedgerCode::PriorEpochCloseAdmissionConflict,
            Some(PriorEpochRefusal::WriterNotLatest),
        );
    }

    let records = failed.start_without_the_dump();
    let held = failed
        .dump
        .records
        .iter()
        .map(|dumped| {
            records
                .iter()
                .filter(|record| id(record) == dumped["draft"]["event_id"])
                .count()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        held,
        [1, 1, 0, 0],
        "the two records ahead of the import, once, and nothing from it on"
    );
    assert_eq!(count(&records, EventType::LedgerDumpImported), 0);
}
