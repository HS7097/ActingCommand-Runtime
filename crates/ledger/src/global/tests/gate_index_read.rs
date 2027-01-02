// SPDX-License-Identifier: AGPL-3.0-only

// The index reads of a start and the ledger's read budget (since 0.12.206;
// `contracts/ledger-observer.md` §11.5, "The read budget"; `GlobalLedger::index_records`): one command
// lists the rows, further ones read their records, fewer a command than a read visits between two looks
// at its clock. Before, one command read them all, and from 256 rows on a slow disk failed the start.
// - (a) More rows than that, under a clock that finds the budget spent at each look: the records are
//   those read within the budget, and no command reads more than a batch of them. (Red with one batch of
//   all rows: the command is stopped at its 256th.)
// - (b) What is written between the listing and the reads is not in the answer: not the newer record of a
//   listed key, not a new key, not the later position; the next read has all three. (Red when a later
//   command looks at the index again, or tells the position.)
// - (c) A row of a later batch whose hash is not its record's, and one whose record is missing, stop the
//   read with the fatal `ledger_tag_index_mismatch`, as before. (Red without the check of either.)
// - (d) The one load no budget stops (`GlobalLedger::tagged_state`) says that it is past the budget while
//   it goes on, once, also when it fails later, and never within the budget; and the writer moves at each
//   row its statement lists, before the first record is read. (Red when it is said at the end alone, or
//   when the statement is one step.)
//
// Past the budget is a clock that moves 1 ms each time it is read, under a budget of 1 ms; within it is a
// clock that stands. Real formal SQLite roots; nothing sleeps and no test reads a clock itself.

use crate::codes::LedgerLocation;
use crate::global::index_read::INDEX_BATCH_ROWS;
use crate::global::{
    GlobalLedger, GlobalLedgerError, LedgerFailurePlan, LedgerIndexRecords, LedgerIndexRole,
    LedgerMaintenance, LedgerMonotonicClock, LedgerOpenTiming, LedgerReadOverrun,
    LedgerWritePolicy, ReclaimForTest, Sha256SecretFingerprinter, reclaim_for_test,
};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventQuery, EventSeverity,
    EventSource, IdentifierIssuer, OriginModule, PolicyBreakInRecord, PolicyControlStateRecord,
    PolicyPayloadDraft,
};
use actingcommand_runtime_database::{MaintenanceLimits, RuntimeDatabase};
use actingcommand_runtime_state::RuntimeStateStore;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

/// The State key (a bootstrap seed of at least 16 bytes), the writers' owner id and the application:
/// neutral fixture words.
const STATE_KEY: &[u8] = b"ledger-index-read-fixture";
const OWNER: &str = "ledger-index-read-fixture";
const ALIAS: &str = "fixture-instance-a";
const AT_MS: u64 = 1_893_456_000_000;
/// The keys of the fixture: more than a read visits between two looks at its clock, so more than a
/// batch holds.
const PAIRS: usize = 300;
const DECISION_MEMORY: &str = "decision_memory/";
const BUDGET: Duration = Duration::from_millis(1);

fn standing() -> LedgerMonotonicClock {
    Arc::new(|| 0_u64)
}

fn moving() -> LedgerMonotonicClock {
    let now_ms = AtomicU64::new(0);
    Arc::new(move || now_ms.fetch_add(1, Ordering::SeqCst))
}

fn key(pair: usize) -> String {
    format!("{DECISION_MEMORY}{ALIAS}/{}", task(pair))
}

fn task(pair: usize) -> String {
    format!("fixture.pair.{pair:03}")
}

/// A closed formal root that holds one value record of each of [`PAIRS`] pairs, in the pairs' order.
struct Fixture {
    dir: TempDir,
    database: Arc<RuntimeDatabase>,
    ids: IdentifierIssuer,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("state root");
        let database = Arc::new(
            RuntimeStateStore::open_database(dir.path(), STATE_KEY).expect("State database"),
        );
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
        let ledger = maintenance
            .open_writer(Arc::clone(&database), OWNER.into())
            .expect("formal writer");
        let fixture = Self {
            dir,
            database,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
        };
        for pair in 0..PAIRS {
            fixture.record(&ledger, pair, 1);
        }
        ledger.close().expect("close the formal writer");
        fixture
    }

    /// Appends the value record of a pair that made `runs` runs; its sequence.
    fn record(&self, ledger: &GlobalLedger, pair: usize, runs: u32) -> u64 {
        let state = PolicyControlStateRecord {
            instance_id: ALIAS.to_owned(),
            task_id: task(pair),
            daily_counts: Vec::new(),
            window_counts: 0,
            window_runtime_ms: 0,
            active_window: None,
            failure_streak: None,
            retry_round: None,
            dispatch_clock: None,
            condition_reruns: None,
            failure_settled: None,
            dispatches: Vec::new(),
            break_in: Some(PolicyBreakInRecord {
                content_hash: "0123456789ab".to_owned(),
                runs,
                first_settled_at_unix_ms: AT_MS,
            }),
        };
        let draft = EventDraft::new(
            self.ids.mint_event_id().expect("event id"),
            AT_MS,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default()
                .with_request_id(self.ids.mint_request_id().expect("request id"))
                .with_correlation_id(self.ids.mint_correlation_id().expect("correlation id"))
                .with_action_id(self.ids.mint_action_id().expect("action id")),
            PolicyPayloadDraft::control_state_recorded(state, AuditInput::new()).into(),
        )
        .sanitize(&Sha256SecretFingerprinter::new(OWNER.as_bytes()).expect("fingerprinter"))
        .expect("a fixture record");
        ledger
            .append(draft)
            .expect("append a fixture record")
            .sequence()
    }

    /// The writer of a Runtime over the root, its reads under [`BUDGET`] on `clock`, and what it says of
    /// a load past the budget. Nothing but the writer's own work reads the clock: its probe does not look
    /// while a test runs, and its reader pool builds nothing.
    fn open(&self, clock: LedgerMonotonicClock) -> (GlobalLedger, Said) {
        let epoch = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_owner_epoch()
            .expect("owner epoch")
            .transport();
        let policy = LedgerWritePolicy::new(1, vec![0], 86_400_000, 3_600_000, 1_073_741_824)
            .expect("write policy");
        let state_root = self.dir.path().canonicalize().expect("state root");
        let said = Said::default();
        let heard = Arc::clone(&said.0);
        let plan = LedgerFailurePlan::new(policy, &state_root, None, epoch, AT_MS)
            .with_read_budget(BUDGET)
            .with_clock(clock)
            .with_lab_relations_timeout_for_test(None)
            .with_read_overrun_report(Arc::new(move |overrun: &LedgerReadOverrun| {
                heard.lock().expect("what was said").push(*overrun);
            }));
        let limits = MaintenanceLimits::default();
        let ledger = LedgerMaintenance::acquire(
            self.dir.path(),
            false,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("maintenance owner")
        .open_writer_timed(
            Arc::clone(&self.database),
            OWNER.into(),
            Some(plan),
            &mut LedgerOpenTiming::default(),
        )
        .expect("the writer opens");
        (ledger, said)
    }

    /// Takes the record at `sequence` out of the ledger, which then does not say that it is gone.
    fn lose(&self, sequence: u64) {
        reclaim_for_test(&self.database, &[sequence], ReclaimForTest::Lost)
            .expect("lose the record");
    }
}

/// What the writer said of a load past the read budget.
#[derive(Default)]
struct Said(Arc<Mutex<Vec<LedgerReadOverrun>>>);

impl Said {
    fn all(&self) -> Vec<LedgerReadOverrun> {
        self.0.lock().expect("what was said").clone()
    }
}

fn decision_memory(ledger: &GlobalLedger) -> LedgerIndexRecords {
    ledger
        .index_records(LedgerIndexRole::State, &[DECISION_MEMORY])
        .expect("the pairs' records")
}

fn named(error: &GlobalLedgerError) -> (&'static str, bool) {
    (error.code(), error.is_fatal())
}

#[test]
fn ir_a_more_rows_than_one_read_visits_are_read_past_the_budget_in_batches() {
    let fixture = Fixture::new();
    let (ledger, _) = fixture.open(standing());
    let within = decision_memory(&ledger);
    ledger.close().expect("close the writer");
    let keys = within
        .records
        .iter()
        .map(|record| record.key.clone())
        .collect::<Vec<_>>();
    assert_eq!(keys, (0..PAIRS).map(key).collect::<Vec<_>>());

    let (ledger, _) = fixture.open(moving());
    let stopped = ledger
        .query(EventQuery::default())
        .expect_err("one command that reads as many records is stopped");
    assert_eq!(named(&stopped), ("ledger_read_budget_exceeded", false));
    let _ = ledger.take_writer_peak();
    assert_eq!(decision_memory(&ledger), within);
    assert_eq!(
        ledger.take_writer_peak().largest_read_events,
        INDEX_BATCH_ROWS as u64
    );
    ledger.close().expect("close the writer");
}

#[test]
fn ir_b_what_is_written_after_the_rows_were_listed_is_not_in_the_answer() {
    let fixture = Fixture::new();
    let (ledger, _) = fixture.open(moving());
    let before = decision_memory(&ledger);
    let list = ledger
        .index_list(LedgerIndexRole::State, &[DECISION_MEMORY])
        .expect("the rows");
    // The row of the first pair names its newer record from here on, and there is a pair more.
    let again = fixture.record(&ledger, 0, 2);
    let added = fixture.record(&ledger, PAIRS, 1);
    let listed = ledger.listed_records(list).expect("the listed records");
    assert_eq!(listed, before);

    let after = decision_memory(&ledger);
    assert_eq!(after.through_sequence, added);
    let newest = after.records[after.records.len() - 2..]
        .iter()
        .map(|record| (record.key.clone(), record.event.sequence()))
        .collect::<Vec<_>>();
    assert_eq!(after.records.len(), PAIRS + 1);
    assert_eq!(newest, [(key(0), again), (key(PAIRS), added)]);
    ledger.close().expect("close the writer");
}

#[test]
fn ir_c_a_row_that_disagrees_or_has_no_record_stops_the_read_with_its_own_code() {
    let fixture = Fixture::new();
    let (ledger, _) = fixture.open(moving());
    let last = decision_memory(&ledger)
        .records
        .pop()
        .expect("the last pair's record");
    let refused = || {
        ledger
            .index_records(LedgerIndexRole::State, &[DECISION_MEMORY])
            .expect_err("the last row, in the second batch, is refused")
    };
    let names_no_hash = |error: &GlobalLedgerError| {
        error
            .detail()
            .is_some_and(|detail| detail.ends_with("record_sha256=-"))
    };

    fixture
        .database
        .connection(LedgerLocation::MaintainLedger.location())
        .expect("the shared connection")
        .execute(
            "UPDATE ledger_index SET value_sha256=?1 WHERE role='state' AND key=?2",
            [format!("sha256:{}", "0".repeat(64)), last.key.clone()],
        )
        .expect("doctor the row");
    let disagrees = refused();
    assert_eq!(named(&disagrees), ("ledger_tag_index_mismatch", true));
    assert!(!names_no_hash(&disagrees), "{disagrees:?}");

    fixture.lose(last.event.sequence());
    let missing = refused();
    assert_eq!(named(&missing), ("ledger_tag_index_mismatch", true));
    assert!(names_no_hash(&missing), "{missing:?}");
    ledger.close().expect("close the writer");
}

#[test]
fn ir_d_the_load_no_budget_stops_says_that_it_goes_on_past_it_also_when_it_fails() {
    let fixture = Fixture::new();
    let (ledger, said) = fixture.open(standing());
    let load = ledger
        .tagged_state(&[DECISION_MEMORY])
        .expect("the load within the budget");
    assert_eq!(
        (load.records.len(), load.overrun, said.all()),
        (PAIRS, None, Vec::new())
    );
    let last = load.records[PAIRS - 1].event.sequence();
    ledger.close().expect("close the writer");

    let (ledger, said) = fixture.open(moving());
    let load = ledger
        .tagged_state(&[DECISION_MEMORY])
        .expect("the load past the budget");
    let whole = load.overrun.expect("the load took the budget and longer");
    // One reading at each listed row and one at each record read.
    assert!(whole.elapsed_ms >= 2 * PAIRS as u64, "{whole:?}");
    let heard = said.all();
    let [going_on] = heard.as_slice() else {
        panic!("said once: {heard:?}");
    };
    assert_eq!(going_on.budget_ms, 1);
    assert!(
        going_on.elapsed_ms < PAIRS as u64,
        "said as soon as the budget was spent: {going_on:?} of {whole:?}"
    );
    ledger.close().expect("close the writer");

    let (ledger, said) = fixture.open(moving());
    fixture.lose(last);
    let refused = ledger
        .tagged_state(&[DECISION_MEMORY])
        .expect_err("a record is missing");
    assert_eq!(named(&refused), ("ledger_tag_index_mismatch", true));
    assert_eq!(said.all().len(), 1);
    ledger.close().expect("close the writer");
}
