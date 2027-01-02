// SPDX-License-Identifier: AGPL-3.0-only

// A start's load of the instance facts and the ledger's read budget (since 0.12.206;
// `contracts/ledger-observer.md` §11.5, "The read budget"; `GlobalLedger::tagged_state`): the load is one
// command of the writer, and one that took `ledger_observer.read_budget_ms` failed the start
// (`fact_store_recovery_failed`), so a disk that was slow once kept the Runtime down.
// - (a) Past the budget the load has the facts, the ended ones, the pending ends and the position it has
//   within it, and says how long it took. It is the first read of its kind alone that the budget does not
//   stop: a read of the whole ledger before it and after it, the same read once more and the same load
//   once more are stopped, as at every time before.
// - (b) A fact whose record is missing stops a load past the budget with the code it always had.
// - (c) A Runtime starts past the budget and has the line that says so; within it there is none.
//
// Past the budget is a clock that moves 1 ms each time it is read, under a budget of 1 ms: every look at
// it finds the budget spent, however fast the rows are read. Within it is a clock that stands.

use super::gate_285_r3::{ONE, TWO, published};
use super::gate_422_ln2::{BASE_MS, Fixture};
use super::*;
use crate::fact_store::{FactStoreView, InstanceFactStore, TAGGED_STATE_PREFIXES};
use crate::recovery_timing::fact_load_line;
use actingcommand_ledger::{
    GlobalLedgerResult, LedgerFailurePlan, LedgerMaintenance, LedgerMonotonicClock,
    LedgerOpenTiming, LedgerReadOverrun, LedgerWritePolicy, ReclaimForTest, reclaim_for_test,
};
use actingcommand_runtime_database::{MaintenanceLimits, RuntimeDatabase};

/// More facts, and records, than a read visits between two looks at its clock
/// (`READ_BUDGET_CHECK_ROWS` of the ledger, 256).
const FACTS: usize = 300;
const BUDGET: Duration = Duration::from_millis(1);

fn standing() -> LedgerMonotonicClock {
    Arc::new(|| 0_u64)
}

fn moving() -> LedgerMonotonicClock {
    let now_ms = AtomicU64::new(0);
    Arc::new(move || now_ms.fetch_add(1, Ordering::SeqCst))
}

/// A ledger of `FACTS` facts of two applications, and after them in the order of the keys: one whose
/// newest reading stands before its last record, one that a step ended with nothing written of it yet,
/// and one whose publication, at the answered sequence, is the last record of a fact.
fn many_facts() -> (Fixture, u64) {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    for (at_ms, of) in (20_u64..).zip([one, two].into_iter().cycle().take(FACTS)) {
        let (key, snapshot) = (format!("env.bulk_{at_ms}"), format!("bulk-{at_ms}"));
        published(&fixture, at_ms, of, &[key.as_str()], &snapshot, Vec::new());
    }
    let step = || vec![EventType::TaskStepFinished];
    published(&fixture, 1_020, two, &["env.hidden"], "hidden-1", step());
    fixture.step_finished(1_040, two.1);
    published(
        &fixture,
        1_050,
        two,
        &["env.hidden"],
        "hidden-2",
        Vec::new(),
    );
    fixture.persist_pending(1_060, &["env.hidden"]);
    published(&fixture, 1_080, two, &["env.open"], "open", step());
    let last = published(&fixture, 1_090, two, &["env.zeta"], "zeta", Vec::new());
    fixture.step_finished(1_100, two.1);
    (fixture, last)
}

/// The writer of a Runtime over a root, under `BUDGET` on a clock of the test's.
struct Opened {
    database: Arc<RuntimeDatabase>,
    state: Arc<RuntimeStateStore>,
    ledger: GlobalLedger,
}

impl Opened {
    fn over(root: &TempDir, clock: LedgerMonotonicClock) -> Self {
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), super::lean_scale::SALT)
                .expect("the State database"),
        );
        let epoch = *IdentifierIssuer::new()
            .expect("issuer")
            .mint_owner_epoch()
            .expect("owner epoch")
            .transport();
        // A probe that does not look while the test runs: the clock is read by the writer's own work.
        let policy = LedgerWritePolicy::new(1, vec![0], 86_400_000, 3_600_000, 1_073_741_824)
            .expect("write policy");
        let state_root = root.path().canonicalize().expect("the state root");
        let plan = LedgerFailurePlan::new(policy, &state_root, None, epoch, BASE_MS)
            .with_read_budget(BUDGET)
            .with_clock(clock);
        let limits = MaintenanceLimits::default();
        let ledger = LedgerMaintenance::acquire(
            root.path(),
            false,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("the maintenance owner")
        .open_writer_timed(
            Arc::clone(&database),
            super::lean_scale::OWNER.into(),
            Some(plan),
            &mut LedgerOpenTiming::default(),
        )
        .expect("the writer");
        let state =
            Arc::new(RuntimeStateStore::from_database(Arc::clone(&database)).expect("state store"));
        Self {
            database,
            state,
            ledger,
        }
    }

    fn load(&self) -> (FactStoreView, Option<LedgerReadOverrun>) {
        let mut overrun = None;
        let store =
            InstanceFactStore::recover_timed(&self.ledger, Arc::clone(&self.state), &mut overrun)
                .expect("the start's load");
        (store.view_for_test(), overrun)
    }

    fn load_refused(&self) -> RuntimeHostError {
        InstanceFactStore::recover(&self.ledger, Arc::clone(&self.state))
            .err()
            .expect("the load is refused")
    }

    fn close(self) {
        self.ledger.close().expect("close the ledger");
    }
}

fn assert_stopped<T: std::fmt::Debug>(read: GlobalLedgerResult<T>) {
    let refused = read.expect_err("the budget stops the read");
    assert_eq!(
        (refused.code(), refused.is_fatal()),
        ("ledger_read_budget_exceeded", false),
        "{refused:?}"
    );
}

#[test]
fn fl_a_a_load_past_the_read_budget_has_the_facts_of_one_within_it_and_no_later_read_goes_past_it()
{
    let (fixture, _) = many_facts();
    let root = fixture.closed();

    let within = Opened::over(&root, standing());
    let (facts, overrun) = within.load();
    assert_eq!(overrun, None);
    within.close();
    // The history left what it set out to leave.
    assert_eq!(facts.active.len(), FACTS + 2);
    let newest = facts
        .active
        .iter()
        .filter(|active| active.record.key == "env.hidden")
        .map(|active| active.record.source_snapshot_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(newest, ["hidden-2"]);
    let pending = facts
        .pending
        .iter()
        .map(|(data, _, _)| data.key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(pending, ["env.open"]);

    let past = Opened::over(&root, moving());
    assert_stopped(past.ledger.query(EventQuery::default()));
    let (late, overrun) = past.load();
    assert_eq!(late, facts);
    let overrun = overrun.expect("the load took the budget and longer");
    assert_eq!(overrun.budget_ms, 1);
    // The writer says at each row that it goes on, which reads the clock: such a load is late, not stuck.
    assert!(overrun.elapsed_ms >= FACTS as u64, "{overrun:?}");

    assert_stopped(past.ledger.query(EventQuery::default()));
    assert_stopped(past.ledger.tagged_state(&TAGGED_STATE_PREFIXES));
    let refused = past.load_refused();
    assert_eq!(refused.code(), "fact_store_recovery_failed", "{refused:?}");
    past.close();
}

#[test]
fn fl_b_a_missing_record_stops_a_load_past_the_read_budget_with_its_own_code() {
    let (fixture, last) = many_facts();
    let root = fixture.closed();
    let past = Opened::over(&root, moving());
    reclaim_for_test(&past.database, &[last], ReclaimForTest::Lost).expect("lose the record");
    let refused = past.load_refused();
    assert_eq!(refused.code(), "ledger_tag_index_mismatch", "{refused:?}");
    assert!(refused.is_fatal(), "{refused:?}");
    past.close();
}

#[test]
fn fl_c_a_runtime_starts_past_the_read_budget_and_says_how_far() {
    let (mut fixture, _) = many_facts();
    fixture.persist_pending(1_110, &["env.open"]);
    let root = fixture.closed();
    let instance = instance_id();
    let started = |clock| {
        RuntimeHost::start(
            config(&root).with_ledger_read_budget_for_test(BUDGET, clock),
            Arc::new(FakeProvider::one(
                "node.a",
                instance,
                Arc::new(FakeState::default()),
            )),
        )
        .expect("the Runtime starts")
    };

    let host = started(standing());
    assert_eq!(host.startup_recovery_for_test().fact_load_overrun, None);
    host.close().expect("close the Runtime");

    let host = started(moving());
    assert!(host.fatal_error().expect("runtime health").is_none());
    let overrun = host
        .startup_recovery_for_test()
        .fact_load_overrun
        .expect("the load took the budget and longer");
    let read_ms = overrun.elapsed_ms;
    assert_eq!(
        fact_load_line(overrun),
        format!(
            "actingd fact_store_load read_ms={read_ms} read_budget_ms=1 over_ms={} segments=1",
            read_ms - 1
        )
    );
    host.close().expect("close the Runtime");
}
