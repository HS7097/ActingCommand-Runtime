// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S1 (`contracts/ledger-observer.md` §11.9): the run index `ledger_run_facts`,
// written with each batch and read by nothing yet.
// - (a) a run's dispatch intent, its main admission and its terminals (completed, failed,
//   cancelled) each give their row, and (Workflow #468 S2c) a dispatch intent of no instance
//   gives its row without an instance; a task record of no instance, a task record that is no
//   semantic fact, a dispatch intent without a run link, an entry layer, another semantic fact and
//   a semantic fact without its run's whole identity give none;
// - (b) after several batches of the writer, and of the synthetic appender (many records a
//   batch), the rows are exactly the rows each record gives, and the extent is `1..=head`;
// - (c) a batch whose index statement fails commits, without its row; the extent stays and the
//   appender gets its record; a normal batch after it leaves the extent before the gap, and the
//   next open (an offline writer's, which has no background fill) keeps the extent and its rows
//   without a line (S2a: the Runtime writer's fill fills the gap, `gate_468_s2a`);
// - (d) records an older build appended (the skip gate) leave the extent behind the head, which
//   the next open keeps with its rows and without a line (S2a); an extent past the head, or
//   missing on an existing table, is untrusted: the open resets it after the head, removes every
//   row and says so in one line;
// - (e) a root with the run index reads the same to an older build's checks as one without it
//   (the four-table count, the stored views, the classification, the source head's read);
// - (f) a new root starts with the extent `1..=0`; a segment import writes each imported record's
//   row and the extent `1..=cutover`, and the writer goes on from it;
// - (g) every statement of the index passes the plan rule (`plan_check`), and the reset's delete
//   of every row reads none (SQLite's truncation);
// - (h) when the open's own step fails (here the reset of an untrusted extent cannot delete the
//   extent row), the open goes on, its timing reports the failed step with its code and operation
//   in one line, and the extent and the rows are as they were (the reset's delete of every row is
//   taken back with the rest);
// - (i) Workflow #468 S2c: a run whose dispatch intent links no instance, and whose admission and
//   terminal link one, gives three rows: its intent's without an instance, its admission's and
//   its terminal's with it.
//
// Real formal SQLite roots; fixed timestamps, no clock, no sleep.

use super::plan_check::check_plan;
use super::run_facts::{LedgerRunFactsSkipGate, RunFactRow, STATEMENTS, run_fact};
use super::*;
use crate::global::{GlobalLedger, LedgerMaintenance, Sha256SecretFingerprinter};
use crate::{SyntheticInstance, SyntheticLedgerSpec, write_synthetic_ledger};
use actingcommand_contract::outcome::{CodeStr, Outcome};
use actingcommand_contract::{
    AuditInput, EffectDisposition, EventAction, EventActor, EventDraft, EventLinksDraft,
    EventOrigin, EventPayloadDraft, EventSeverity, EventSource, IdentifierIssuer, IssuedInstanceId,
    LedgerPayloadDraft, OriginModule, PolicyDispatchEventData, PolicyPayloadDraft,
    PolicyReasonRecord, TaskOutcome, TaskPayloadDraft, TaskSemanticFact,
};
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits};
use actingcommand_runtime_state::RuntimeStateStore;
use std::cell::Cell;
use std::path::Path;
use std::sync::MutexGuard;
use tempfile::TempDir;

// The State key, the writers' owner id and the synthetic instance: neutral fixture words.
pub(super) const STATE_KEY: &[u8] = b"gate-468-s1-fixture";
pub(super) const OWNER: &str = "gate-468-s1-fixture";
const INSTANCE_ID: &str = "\"instance_000000000000000000000000000000b1\"";
pub(super) const AT_MS: u64 = 1_752_147_200_000;
// A policy task id and the main packages of the fixture's runs.
pub(super) const POLICY_TASK: &str = "neutral.daily.collect";
pub(super) const PACKAGE: &str = "neutral.main";
// Registered codes of a failed and a cancelled terminal.
const FAILED_CODE: &str = "capture_failed";
const CANCELLED_CODE: &str = "contained_task_cancelled";
// The synthetic history of (b): small batches, each holding records of several kinds.
const SYNTHETIC_RECORDS: u64 = 3_000;
const SYNTHETIC_BATCH: usize = 97;

fn fingerprinter() -> Sha256SecretFingerprinter {
    Sha256SecretFingerprinter::new(b"gate-468-s1-fixture").expect("fingerprinter")
}

// The database's one connection; held only while a statement runs, never across an open.
pub(super) fn connection(database: &RuntimeDatabase) -> MutexGuard<'_, Connection> {
    database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
}

/// Changes the root through the shared connection, between commits.
pub(super) fn doctor(database: &RuntimeDatabase, sql: &str) {
    connection(database)
        .execute_batch(sql)
        .expect("doctor the fixture");
}

/// An identifier's canonical text.
fn canonical<T: serde::Serialize>(id: &T) -> String {
    match serde_json::to_value(id) {
        Ok(serde_json::Value::String(text)) => text,
        other => panic!("an identifier's text: {other:?}"),
    }
}

/// The code `spelling` names, by the catalog this build embeds.
fn registered(spelling: &'static str) -> Code {
    Code::relayed(spelling).expect("a registered code")
}

/// A stored code's text, read back as a received code.
fn received(text: String) -> CodeStr {
    serde_json::from_value(serde_json::Value::String(text)).expect("a code's text")
}

/// One stored row of the run index; its code read back as a received code. The instance is none
/// only for a dispatch intent that links none (Workflow #468 S2c).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IndexRow {
    pub(super) sequence: u64,
    pub(super) run: String,
    pub(super) instance: Option<String>,
    pub(super) kind: String,
    pub(super) key: Option<String>,
    pub(super) code: Option<CodeStr>,
    pub(super) at: u64,
}

impl IndexRow {
    /// The row `row` of the record at `sequence`, as the table stores it.
    fn of(sequence: u64, row: &RunFactRow) -> Self {
        Self {
            sequence,
            run: row.run_id.clone(),
            instance: row.instance_id.clone(),
            kind: row.kind.to_owned(),
            key: row.key.clone(),
            code: row.code.clone(),
            at: row.timestamp_unix_ms,
        }
    }
}

/// Every row of the run index, by sequence.
pub(super) fn rows(database: &RuntimeDatabase) -> Vec<IndexRow> {
    let connection = connection(database);
    let mut statement = connection
        .prepare(
            "SELECT sequence,run_id,instance_id,kind,key,code,timestamp_unix_ms FROM ledger_run_facts ORDER BY sequence",
        )
        .expect("the run index");
    statement
        .query_map([], |stored| {
            Ok(IndexRow {
                sequence: decode(stored.get(0)?),
                run: stored.get(1)?,
                instance: stored.get::<_, Option<String>>(2)?,
                kind: stored.get(3)?,
                key: stored.get(4)?,
                code: stored.get::<_, Option<String>>(5)?.map(received),
                at: decode(stored.get(6)?),
            })
        })
        .expect("the run index rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("the run index rows")
}

/// The extent row (`from_sequence`, `through_sequence`), when there is one.
pub(super) fn extent(database: &RuntimeDatabase) -> Option<(u64, u64)> {
    let connection = connection(database);
    let mut statement = connection
        .prepare("SELECT from_sequence,through_sequence FROM ledger_run_facts_extent")
        .expect("the extent");
    let extents = statement
        .query_map([], |stored| {
            Ok((decode(stored.get(0)?), decode(stored.get(1)?)))
        })
        .expect("the extent row")
        .collect::<Result<Vec<_>, _>>()
        .expect("the extent row");
    assert!(extents.len() <= 1, "one extent row: {extents:?}");
    extents.first().copied()
}

/// The rows each of `events` gives, by [`run_fact`].
pub(super) fn derived<'a>(events: impl IntoIterator<Item = &'a PersistedEvent>) -> Vec<IndexRow> {
    events
        .into_iter()
        .filter_map(|event| {
            run_fact(event)
                .expect("a record's row")
                .map(|row| IndexRow::of(event.sequence(), &row))
        })
        .collect()
}

/// A formal root as acsetup leaves it, and its writer.
pub(super) fn formal_root(root: &Path) -> (Arc<RuntimeDatabase>, GlobalLedger) {
    let database =
        Arc::new(RuntimeStateStore::open_database(root, STATE_KEY).expect("State database"));
    let limits = MaintenanceLimits::default();
    let maintenance =
        LedgerMaintenance::acquire(root, true, limits, limits.deadline().expect("deadline"))
            .expect("maintenance owner");
    maintenance
        .initialize_empty(&database)
        .expect("formal ledger");
    let ledger = maintenance
        .open_writer(Arc::clone(&database), OWNER.into())
        .expect("formal writer");
    (database, ledger)
}

/// The writer of an existing formal root, opened anew as a start opens it, and the open's timings.
pub(super) fn reopen(database: &Arc<RuntimeDatabase>) -> (GlobalLedger, LedgerOpenTiming) {
    let limits = MaintenanceLimits::default();
    let mut timing = LedgerOpenTiming::default();
    let ledger = LedgerMaintenance::acquire(
        database.root(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner")
    .open_writer_timed(Arc::clone(database), OWNER.into(), None, &mut timing)
    .expect("the writer opens");
    (ledger, timing)
}

/// actingd's line about the run index after an open (`actingd ledger_open <line>`), if any.
pub(super) fn reset_line(timing: &LedgerOpenTiming) -> Option<String> {
    timing.run_facts.map(|reset| reset.line())
}

fn runtime() -> EventOrigin {
    EventOrigin::new(
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
    )
}

fn scheduler() -> EventOrigin {
    EventOrigin::new(
        EventSource::Scheduler,
        OriginModule::Policy,
        EventActor::Scheduler,
    )
}

/// A run's main admission of `package`.
fn admitted(package: &str) -> TaskSemanticFact {
    TaskSemanticFact::PackageAdmitted {
        package_label: package.to_owned(),
        task_label: "fixture-task-468".to_owned(),
        response_deadline_monotonic_ms: None,
        content_hash: None,
        variables: None,
    }
}

/// A run's terminal ending as `task_result`, with the outcome of `code` when it failed or was
/// cancelled.
fn terminal(task_result: TaskOutcome, code: Option<Code>) -> TaskSemanticFact {
    TaskSemanticFact::TerminalCommitted {
        task_result,
        final_page: None,
        executed_steps: Some(0),
        outcome: code.map(|code| Outcome::relayed(code.as_str())),
        failure_severe: false,
        scheduling_disposition: None,
        task_timing: None,
        external_result: None,
    }
}

/// A run of the fixture: the links of its records (its instance, when it has one, and its whole
/// identity) and the texts of its run and instance (none when it has none).
struct Run {
    links: EventLinksDraft,
    run: String,
    instance: Option<String>,
}

/// The records of the fixtures, appended to `ledger`.
pub(super) struct Records<'a> {
    ledger: &'a GlobalLedger,
    ids: IdentifierIssuer,
    decisions: Cell<u64>,
}

impl<'a> Records<'a> {
    pub(super) fn new(ledger: &'a GlobalLedger) -> Self {
        Self {
            ledger,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            decisions: Cell::new(0),
        }
    }

    pub(super) fn instance(&self) -> IssuedInstanceId {
        self.ids.mint_instance_id().expect("instance")
    }

    /// A run on `instance`, or of no instance (as a Lab debug run's records are).
    fn run(&self, instance: Option<IssuedInstanceId>) -> Run {
        let run = self.ids.mint_run_id().expect("run");
        let links = EventLinksDraft::default()
            .with_request_id(self.ids.mint_request_id().expect("request"))
            .with_correlation_id(self.ids.mint_correlation_id().expect("correlation"))
            .with_task_id(self.ids.mint_task_id().expect("task"))
            .with_run_id(run);
        Run {
            links: match instance {
                Some(instance) => links.with_instance_id(instance),
                None => links,
            },
            run: canonical(run.transport()),
            instance: instance.map(|instance| canonical(instance.transport())),
        }
    }

    fn append(
        &self,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> PersistedEvent {
        let draft = EventDraft::new(
            self.ids.mint_event_id().expect("event"),
            AT_MS,
            EventSeverity::Info,
            origin,
            links,
            payload,
        )
        .sanitize(&fingerprinter())
        .expect("a sanitized record");
        self.ledger.append(draft).expect("the record is appended")
    }

    /// A `policy.dispatch_intent` of the policy task `task_id`, linked as `links` say.
    fn dispatch(&self, links: EventLinksDraft, task_id: &str) -> PersistedEvent {
        let index = self.decisions.get() + 1;
        self.decisions.set(index);
        let intent = PolicyDispatchEventData {
            decision_id: format!("decision:gate-468-{index}"),
            task_id: task_id.to_owned(),
            instance_id: "instance:gate-468".to_owned(),
            operation_id: "operation:gate-468".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
            reason_chain_id: format!("reason:gate-468-{index}"),
            reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
            catalog_hash: format!("sha256:{}", "3".repeat(64)),
            catalog_version: 1,
            input_ledger_position: 1,
            fact_snapshot_id: format!("snapshot:gate-468-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 100,
        };
        self.append(
            scheduler(),
            links,
            PolicyPayloadDraft::dispatch_intent(intent, AuditInput::new()).into(),
        )
    }

    /// A semantic task fact of the Runtime, linked as `links` say.
    fn semantic(&self, links: EventLinksDraft, fact: TaskSemanticFact) -> PersistedEvent {
        self.append(
            runtime(),
            links,
            TaskPayloadDraft::semantic(fact, AuditInput::new()).into(),
        )
    }

    /// A task record that is no semantic fact, linked as `links` say.
    fn plain_task(&self, links: EventLinksDraft, payload: TaskPayloadDraft) -> PersistedEvent {
        self.append(runtime(), links, payload.into())
    }

    /// A whole run on `instance`: its dispatch intent, its admission of `package`, its start and
    /// its terminal.
    pub(super) fn whole_run(
        &self,
        instance: IssuedInstanceId,
        package: &str,
    ) -> Vec<PersistedEvent> {
        let run = self.run(Some(instance));
        vec![
            self.dispatch(run.links.clone(), POLICY_TASK),
            self.semantic(run.links.clone(), admitted(package)),
            self.semantic(run.links.clone(), TaskSemanticFact::RunStarted),
            self.semantic(run.links, terminal(TaskOutcome::Success, None)),
        ]
    }
}

fn row(sequence: u64, run: &Run, kind: &str, key: Option<&str>, code: Option<Code>) -> IndexRow {
    IndexRow {
        sequence,
        run: run.run.clone(),
        instance: run.instance.clone(),
        kind: kind.to_owned(),
        key: key.map(str::to_owned),
        code: code.map(CodeStr::from),
        at: AT_MS,
    }
}

#[test]
fn s1_a_each_kind_of_record_gives_its_row_and_the_others_none() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let done = records.run(Some(instance));
    let failed = records.run(Some(instance));
    let cancelled = records.run(Some(instance));
    let lab = records.run(None);
    let debug = records.run(Some(instance));

    let dispatch = records.dispatch(done.links.clone(), POLICY_TASK);
    // A dispatch intent without a run link: no row.
    records.dispatch(
        EventLinksDraft::default()
            .with_instance_id(instance)
            .with_request_id(records.ids.mint_request_id().expect("request"))
            .with_task_id(records.ids.mint_task_id().expect("task")),
        POLICY_TASK,
    );
    // Workflow #468 S2c: a dispatch intent of no instance gives its row, without an instance.
    let unplaced = records.dispatch(lab.links.clone(), POLICY_TASK);
    let admission = records.semantic(done.links.clone(), admitted(PACKAGE));
    // Another semantic fact and an entry layer's admission: no row.
    records.semantic(done.links.clone(), TaskSemanticFact::RunStarted);
    records.semantic(
        done.links.clone(),
        TaskSemanticFact::EntryRecoveryPackageAdmitted {
            package_label: "neutral.outer".to_owned(),
            role: None,
            package_version: None,
        },
    );
    let completed = records.semantic(done.links.clone(), terminal(TaskOutcome::Success, None));
    let failure = records.semantic(
        failed.links.clone(),
        terminal(TaskOutcome::Failure, Some(registered(FAILED_CODE))),
    );
    let cancel = records.semantic(
        cancelled.links.clone(),
        terminal(TaskOutcome::Cancelled, Some(registered(CANCELLED_CODE))),
    );
    // A run of no instance (a Lab debug run's admission and terminal): no row, as before S2c.
    records.semantic(lab.links.clone(), admitted("neutral.lab"));
    records.semantic(lab.links.clone(), terminal(TaskOutcome::Success, None));
    // Task records that are no semantic fact (a debug package's run): no row.
    records.plain_task(
        debug.links.clone(),
        TaskPayloadDraft::requested(EventAction::RuntimeDebugPackage, AuditInput::new()),
    );
    records.plain_task(
        debug.links.clone(),
        TaskPayloadDraft::completed(
            EventAction::RuntimeDebugLabRun,
            EffectDisposition::Performed,
            AuditInput::new(),
        ),
    );
    // A semantic fact on an instance without its run's whole identity: no row, as a run listing
    // lists no such fact as a run's.
    records.semantic(
        EventLinksDraft::default()
            .with_instance_id(instance)
            .with_run_id(records.ids.mint_run_id().expect("run")),
        admitted("neutral.partial"),
    );
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");

    assert_eq!(lab.instance, None, "the run of no instance");
    let expected = vec![
        row(
            dispatch.sequence(),
            &done,
            "dispatch",
            Some(POLICY_TASK),
            None,
        ),
        row(
            unplaced.sequence(),
            &lab,
            "dispatch",
            Some(POLICY_TASK),
            None,
        ),
        row(admission.sequence(), &done, "admitted", Some(PACKAGE), None),
        row(completed.sequence(), &done, "completed", None, None),
        row(
            failure.sequence(),
            &failed,
            "failed",
            None,
            Some(registered(FAILED_CODE)),
        ),
        row(
            cancel.sequence(),
            &cancelled,
            "cancelled",
            None,
            Some(registered(CANCELLED_CODE)),
        ),
    ];
    assert_eq!(
        rows(&database),
        expected,
        "a row for each run fact, none for the other records"
    );
    assert_eq!(
        extent(&database),
        Some((1, head)),
        "the extent follows each batch"
    );
}

/// A closed formal root holding the synthetic ledger (LN-1) in batches of `SYNTHETIC_BATCH`
/// records, and its head.
fn synthetic_root() -> (TempDir, Arc<RuntimeDatabase>, u64) {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    ledger.close().expect("close the formal writer");
    let mut spec = SyntheticLedgerSpec::new(
        SYNTHETIC_RECORDS,
        vec![SyntheticInstance {
            alias: "fixture-instance-a".to_owned(),
            instance_id: serde_json::from_str(INSTANCE_ID).expect("a fixture instance id"),
        }],
    );
    spec.batch_records = SYNTHETIC_BATCH;
    let generated = write_synthetic_ledger(&database, &spec).expect("the synthetic ledger");
    assert!(generated.batches > 1, "several batches: {generated:?}");
    (dir, database, generated.head_sequence)
}

/// Every record of the closed root, as `ledger-maintenance verify --full` reads them.
pub(super) fn verified_records(database: &RuntimeDatabase) -> Vec<PersistedEvent> {
    let limits = MaintenanceLimits::default();
    let maintenance = LedgerMaintenance::acquire(
        database.root(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner");
    let (events, _) = maintenance
        .verify_formal(database, &mut LedgerOpenTiming::default())
        .expect("the whole ledger, verified");
    maintenance.close().expect("close the maintenance owner");
    events
}

#[test]
fn s1_b_after_several_batches_the_rows_are_each_records_rows_and_the_extent_reaches_the_head() {
    // The writer's batches: two instances' runs, each record committed on its own.
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instances = [records.instance(), records.instance()];
    let mut written = Vec::new();
    for index in 0..6 {
        let run = records.run(Some(instances[index % 2]));
        written.push(records.dispatch(run.links.clone(), &format!("neutral.task-{index}")));
        written.push(records.semantic(
            run.links.clone(),
            admitted(&format!("neutral.pack-{index}")),
        ));
        written.push(records.semantic(run.links.clone(), TaskSemanticFact::RunStarted));
        written.push(records.semantic(
            run.links,
            match index % 3 {
                0 => terminal(TaskOutcome::Success, None),
                1 => terminal(TaskOutcome::Failure, Some(registered(FAILED_CODE))),
                _ => terminal(TaskOutcome::Cancelled, Some(registered(CANCELLED_CODE))),
            },
        ));
    }
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    let expected = derived(&written);
    assert_eq!(expected.len(), 18, "three rows a run: {expected:?}");
    assert_eq!(rows(&database), expected, "the rows are each record's rows");
    assert_eq!(
        extent(&database),
        Some((1, head)),
        "the extent reaches the head"
    );

    // The synthetic appender's batches, each of many records of several runs.
    let (_synthetic_dir, synthetic, synthetic_head) = synthetic_root();
    let expected = derived(&verified_records(&synthetic));
    assert!(
        expected.iter().any(|row| row.kind == "admitted")
            && expected.iter().any(|row| row.kind == "completed"),
        "admissions and terminals: {expected:?}"
    );
    assert_eq!(
        rows(&synthetic),
        expected,
        "the synthetic batches' rows are each record's rows"
    );
    assert_eq!(
        extent(&synthetic),
        Some((1, synthetic_head)),
        "the extent reaches the synthetic head"
    );
}

#[test]
fn s1_c_a_failed_index_statement_leaves_the_batch_committed_without_rows_and_the_extent_still() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let first = records.run(Some(instance));
    let written = [
        records.dispatch(first.links.clone(), POLICY_TASK),
        records.semantic(first.links.clone(), admitted(PACKAGE)),
    ];
    let kept = ledger.latest_sequence().expect("head");
    assert_eq!(rows(&database), derived(&written));
    assert_eq!(extent(&database), Some((1, kept)));

    // Every insert into the index fails, as a failing statement of the index does.
    doctor(
        &database,
        "CREATE TRIGGER gate_468_s1_refuse BEFORE INSERT ON ledger_run_facts BEGIN SELECT RAISE(ABORT, 'gate-468-s1-fixture'); END;",
    );
    let refused = records.semantic(first.links, terminal(TaskOutcome::Success, None));
    assert!(
        run_fact(&refused).expect("its row").is_some(),
        "a record that gives a row"
    );
    assert_eq!(
        (refused.sequence(), ledger.latest_sequence().expect("head")),
        (kept + 1, kept + 1),
        "the appender got its record: the batch committed"
    );
    assert_eq!(
        rows(&database),
        derived(&written),
        "no row of the failed batch"
    );
    assert_eq!(extent(&database), Some((1, kept)), "the extent stays");

    // A normal batch after it commits without its row: the extent stays before the gap, which
    // this writer (no failure plan, so no background fill) does not fill.
    doctor(&database, "DROP TRIGGER gate_468_s1_refuse");
    let second = records.run(Some(instance));
    let after = records.dispatch(second.links, POLICY_TASK);
    let head = ledger.latest_sequence().expect("head");
    assert_eq!(after.sequence(), head, "the normal batch committed");
    assert_eq!(rows(&database), derived(&written), "no row after the gap");
    assert_eq!(
        extent(&database),
        Some((1, kept)),
        "the extent stays before the gap"
    );
    ledger.close().expect("close the writer");

    // S2a: the next open keeps the extent behind the head and its rows, without a line; the gap
    // is the Runtime writer's background fill's.
    let (ledger, timing) = reopen(&database);
    let reopened = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    assert!(reopened > kept, "the gap is still there");
    assert_eq!(reset_line(&timing), None, "a kept extent says nothing");
    assert_eq!(rows(&database), derived(&written), "the rows are kept");
    assert_eq!(extent(&database), Some((1, kept)), "the extent is kept");
}

#[test]
fn s1_d_an_extent_behind_the_head_is_kept_and_an_untrusted_one_reset_at_the_next_open() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let before = records.whole_run(instance, PACKAGE);
    let kept = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&before));

    // A writer that writes no run index, as an older build's does.
    let gate = LedgerRunFactsSkipGate::arm(dir.path()).expect("the skip gate");
    let (older, _) = reopen(&database);
    let appended = Records::new(&older).whole_run(instance, "neutral.older");
    let head = older.latest_sequence().expect("head");
    older.close().expect("close the older writer");
    drop(gate);
    assert!(
        appended.iter().all(|event| event.sequence() > kept),
        "appended after the extent"
    );
    assert_eq!(
        rows(&database),
        derived(&before),
        "no row for what it appended"
    );
    assert_eq!(extent(&database), Some((1, kept)), "the extent stays");

    // S2a: the next open keeps the extent behind the head and its rows, and says nothing; a batch
    // after it writes no row while the gap is open (this writer has no background fill).
    let (ledger, timing) = reopen(&database);
    let reopened = ledger.latest_sequence().expect("head");
    assert!(reopened >= head);
    assert_eq!(reset_line(&timing), None, "a kept extent says nothing");
    assert_eq!(rows(&database), derived(&before), "the rows are kept");
    assert_eq!(extent(&database), Some((1, kept)), "the extent is kept");
    Records::new(&ledger).whole_run(instance, "neutral.after");
    let latest = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    assert!(latest > reopened);
    assert_eq!(rows(&database), derived(&before), "no row past the gap");
    assert_eq!(extent(&database), Some((1, kept)));

    // An extent past the head is untrusted: the open resets it after the head, removes every row
    // and says so in one line.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(latest + 5)
        ),
    );
    let (ledger, timing) = reopen(&database);
    ledger.close().expect("close the writer");
    assert_eq!(
        reset_line(&timing),
        Some(format!(
            "run_facts=reset stage=verify_ledger_run_facts through_sequence={} head_sequence={latest}",
            latest + 5
        )),
        "one line names the untrusted extent"
    );
    assert!(rows(&database).is_empty());
    assert_eq!(extent(&database), Some((latest + 1, latest)));

    // So is an extent missing on a table that exists.
    doctor(&database, "DELETE FROM ledger_run_facts_extent");
    let (ledger, timing) = reopen(&database);
    ledger.close().expect("close the writer");
    assert_eq!(
        reset_line(&timing),
        Some(format!(
            "run_facts=reset stage=verify_ledger_run_facts through_sequence=none head_sequence={latest}"
        )),
        "one line names the missing extent"
    );
    assert_eq!(extent(&database), Some((latest + 1, latest)));
}

/// What an older build reads of a root before it reads the ledger: the four-table count, the
/// stored views' check, the schema and formal checks of its open, and the Release baseline's read
/// from the source head.
#[derive(Debug, PartialEq, Eq)]
struct OlderReads {
    tables: i64,
    views: bool,
    schema: bool,
    ready: bool,
    no_baseline: bool,
}

fn older_reads(database: &RuntimeDatabase) -> OlderReads {
    let (tables, stored_views) = {
        let connection = connection(database);
        (
            table_count(&connection).expect("the four-table count"),
            views::installed(&connection).expect("the stored views' check"),
        )
    };
    let no_baseline = {
        let mut guard = connection(database);
        let transaction = guard.transaction().expect("a read transaction");
        let source =
            read_release_baseline_source(database, &database.borrow_transaction(&transaction))
                .expect("the source head's read");
        transaction.rollback().expect("end the read");
        source.is_none()
    };
    OlderReads {
        tables,
        views: stored_views,
        schema: has_schema(database).expect("the schema check"),
        ready: formal_ready(database).expect("the formal classification"),
        no_baseline,
    }
}

#[test]
fn s1_e_a_root_with_the_run_index_reads_as_before_to_an_older_builds_checks() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let written = records.whole_run(records.instance(), PACKAGE);
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&written));
    assert!(!rows(&database).is_empty(), "the root holds run index rows");

    let with_index = older_reads(&database);
    assert_eq!(
        with_index,
        OlderReads {
            tables: 4,
            views: true,
            schema: true,
            ready: true,
            no_baseline: true,
        },
        "the four ledger tables, the stored views, a formal root"
    );
    // The same root without the run index, as an older build left it: the same reads.
    doctor(
        &database,
        "DROP TABLE ledger_run_facts; DROP TABLE ledger_run_facts_extent;",
    );
    assert_eq!(
        older_reads(&database),
        with_index,
        "the run index changes none of them"
    );
}

#[test]
fn s1_f_a_segment_import_covers_its_records_and_a_new_root_starts_at_one_through_zero() {
    // A new root: the extent `1..=0`, no row.
    let dir = tempfile::tempdir().expect("state root");
    let database =
        Arc::new(RuntimeStateStore::open_database(dir.path(), STATE_KEY).expect("State database"));
    let limits = MaintenanceLimits::default();
    let maintenance = LedgerMaintenance::acquire(
        dir.path(),
        true,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner");
    maintenance
        .initialize_empty(&database)
        .expect("formal ledger");
    assert_eq!(extent(&database), Some((1, 0)), "a new root's extent");
    assert!(rows(&database).is_empty());
    let ledger = maintenance
        .open_writer(Arc::clone(&database), OWNER.into())
        .expect("formal writer");
    assert_eq!(
        extent(&database),
        Some((1, ledger.latest_sequence().expect("head"))),
        "its first open keeps it"
    );
    ledger.close().expect("close the writer");

    // A segment ledger with a run's records, imported.
    let source_dir = tempfile::tempdir().expect("state root");
    let database = Arc::new(
        RuntimeDatabase::open_with_initializer::<GlobalLedgerError>(
            source_dir.path(),
            b"gate-468-s1-import",
            |_| Ok(()),
            |_| Ok(()),
        )
        .expect("an empty physical owner"),
    );
    let legacy = GlobalLedger::open(GlobalLedgerConfig::new(
        source_dir.path().join("ledger"),
        "source",
    ))
    .expect("segment source");
    let records = Records::new(&legacy);
    let instance = records.instance();
    let imported = records.whole_run(instance, PACKAGE);
    let completion_id = records.ids.mint_event_id().expect("event");
    legacy.close().expect("close the segment source");
    let limits = MaintenanceLimits::default();
    let maintenance = LedgerMaintenance::acquire(
        source_dir.path(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("closed source");
    let source = maintenance.source().expect("complete source");
    let record = source
        .migration_record(
            &actingcommand_runtime_database::digest(b"backup fixture"),
            &actingcommand_runtime_database::digest(b"state fixture"),
        )
        .expect("migration identity");
    let completion = EventDraft::new(
        completion_id,
        AT_MS + 1,
        EventSeverity::Info,
        EventOrigin::new(
            EventSource::System,
            OriginModule::GlobalLedger,
            EventActor::System,
        ),
        EventLinksDraft::default(),
        LedgerPayloadDraft::migrated(record.clone(), AuditInput::new()).into(),
    )
    .sanitize(&fingerprinter())
    .expect("typed completion");
    maintenance
        .import(&database, &source, &record, completion, false)
        .expect("import");
    assert_eq!(
        rows(&database),
        derived(&imported),
        "each imported record's row"
    );
    assert_eq!(
        extent(&database),
        Some((1, record.cutover_sequence)),
        "the extent covers the import"
    );

    // The writer goes on from it.
    let ledger = maintenance
        .open_writer(Arc::clone(&database), OWNER.into())
        .expect("formal writer");
    let next = Records::new(&ledger).whole_run(instance, "neutral.next");
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    let mut expected = derived(&imported);
    expected.extend(derived(&next));
    assert_eq!(rows(&database), expected);
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s1_g_every_statement_of_the_run_index_passes_the_plan_rule() {
    for sql in STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        if sql.starts_with("DELETE") && !sql.contains("WHERE") {
            // The reset's delete of every row reads none: SQLite clears the table's pages.
            assert!(check.plan.is_empty(), "{sql}: {check:?}");
        } else if sql.contains("FROM ledger_run_facts")
            || sql.starts_with("UPDATE ledger_run_facts")
        {
            // A statement that selects rows of the index finds them by its key.
            assert!(
                check
                    .plan
                    .iter()
                    .any(|step| step.starts_with("SEARCH ledger_run_facts")),
                "{sql}: {check:?}"
            );
        }
    }
}

#[test]
fn s1_h_a_failed_open_step_keeps_the_index_as_it_was_and_reports_the_failure_in_one_line() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let before = records.whole_run(instance, PACKAGE);
    let kept = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");

    // Records an older build appended, then an extent past the head: untrusted, so the next open
    // resets it (S2a: one only behind the head is kept).
    let gate = LedgerRunFactsSkipGate::arm(dir.path()).expect("the skip gate");
    let (older, _) = reopen(&database);
    Records::new(&older).whole_run(instance, "neutral.older");
    let head = older.latest_sequence().expect("head");
    older.close().expect("close the older writer");
    drop(gate);
    let past = head + 5;
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(past)
        ),
    );
    let stored = rows(&database);
    assert_eq!(stored, derived(&before));
    assert!(!stored.is_empty(), "rows the reset would remove");
    assert_eq!(
        extent(&database),
        Some((1, past)),
        "the extent past the head"
    );

    // The reset cannot delete the extent row, which it deletes after every row of the index.
    doctor(
        &database,
        "CREATE TRIGGER gate_468_s1_keep BEFORE DELETE ON ledger_run_facts_extent BEGIN SELECT RAISE(ABORT, 'gate-468-s1-fixture'); END;",
    );
    let (ledger, timing) = reopen(&database);
    let reopened = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    assert!(reopened > kept, "the open went on past the extent");
    let reported = timing.run_facts.expect("the open's step reports");
    assert_eq!(
        (reported.stage, reported.sequence, reported.cause),
        (
            LedgerLocation::BuildLedgerRunFacts,
            None,
            Some(("ledger_sqlite_failed", "build_ledger_run_facts")),
        ),
        "the failed step, with its code and operation"
    );
    assert_eq!(
        reset_line(&timing),
        Some(format!(
            "run_facts=failed stage=build_ledger_run_facts cause=ledger_sqlite_failed cause_operation=build_ledger_run_facts head_sequence={reopened}"
        )),
        "one line names the failed step"
    );
    // The step's transaction is taken back whole, the delete of every row with it.
    assert_eq!(rows(&database), stored, "the rows stay");
    assert_eq!(extent(&database), Some((1, past)), "the extent stays");
}

#[test]
fn s1_i_an_intent_of_no_instance_and_its_runs_admission_and_terminal_on_one_give_their_rows() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    // One run: its dispatch intent links the run and no instance; its admission, start and
    // terminal link the instance and the run's whole identity.
    let unplaced = records.run(None);
    let placed = Run {
        links: unplaced.links.clone().with_instance_id(instance),
        run: unplaced.run.clone(),
        instance: Some(canonical(instance.transport())),
    };
    let intent = records.dispatch(unplaced.links.clone(), POLICY_TASK);
    let admission = records.semantic(placed.links.clone(), admitted(PACKAGE));
    let started = records.semantic(placed.links.clone(), TaskSemanticFact::RunStarted);
    let failure = records.semantic(
        placed.links.clone(),
        terminal(TaskOutcome::Failure, Some(registered(FAILED_CODE))),
    );
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");

    let expected = vec![
        row(
            intent.sequence(),
            &unplaced,
            "dispatch",
            Some(POLICY_TASK),
            None,
        ),
        row(
            admission.sequence(),
            &placed,
            "admitted",
            Some(PACKAGE),
            None,
        ),
        row(
            failure.sequence(),
            &placed,
            "failed",
            None,
            Some(registered(FAILED_CODE)),
        ),
    ];
    assert_eq!(unplaced.instance, None, "the intent links no instance");
    assert_eq!(
        rows(&database),
        expected,
        "the intent's row without an instance, the admission's and the terminal's with it"
    );
    assert_eq!(
        rows(&database),
        derived(&[intent, admission, started, failure]),
        "each record's row"
    );
    assert_eq!(
        extent(&database),
        Some((1, head)),
        "the extent follows each batch"
    );
}
