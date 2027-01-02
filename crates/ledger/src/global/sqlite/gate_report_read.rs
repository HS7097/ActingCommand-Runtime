// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.205 (`contracts/ledger-store.md`, "A report's reads"): the reads of a report that
// answers by its deadline with what it read (`LedgerReportReader`, `actingd suspended`).
// - (a) every statement is driven by an index with a key or a sequence bound, and none sorts the
//   rows it selects (but for a list of at most a page of sequences, ordered as it is read);
// - (b) the deadline is looked at inside a statement: wherever it passes, the next look stops the
//   read, the pages read before it are kept and the read says it is not whole; an opening it stops
//   answers no reader;
// - (c) four times the history costs the reads of a report no more than half as many SQLite steps
//   again, and the same rows: four times the earlier runs of the same 288 pairs (their dispatch
//   intents, admissions, terminals, execution records, value records and planning signals), and four
//   times the capture records after them;
// - (d) a reader stays at the head it pinned, whatever the writer commits after;
// - (e) a policy task's dispatches come from the run index, newest first, and a reader is told when
//   the index does not hold the whole history;
// - (f) an index that ends before the asked bound answers no dispatch at all: one it lacks would be
//   newer than every one it holds; and the index is judged as it is when its rows are read, not as
//   it was at the opening.
//
// Real formal SQLite roots. The deadline is the fake read clock's (`LedgerReadClock`), which passes
// after a number of looks; the work is counted in SQLite steps and rows. No sleep, no wall clock.

use super::super::gate_468_s1::{AT_MS, PACKAGE, POLICY_TASK, Records, doctor, formal_root};
use super::super::plan_check::check_plan;
use super::*;
use crate::{
    LedgerReadClock, LedgerReadCounter, SyntheticInstance, SyntheticLedgerSpec,
    SyntheticScheduleSpec, write_synthetic_ledger, write_synthetic_schedule,
};
use std::cmp::Reverse;
use tempfile::TempDir;

/// The step SQLite adds when it sorts rows for an ORDER BY.
const SORT: &str = "USE TEMP B-TREE";
const INSTANCE_ID: &str = "\"instance_000000000000000000000000000000c1\"";
/// The runs of the fixture, each with one dispatch intent, and the rows of one page of a walk.
const RUNS: usize = 10;
const PAGE_ROWS: usize = 4;
/// The steps between two looks at the deadline: far fewer than one page's statement takes.
const CHECK_VM_STEPS: u32 = 5;
/// The pairs of (c): each of the tasks on each instance.
const SCHEDULE_INSTANCES: u64 = 32;
const SCHEDULE_TASKS: u64 = 9;
const SCHEDULE_PAIRS: usize = (SCHEDULE_INSTANCES * SCHEDULE_TASKS) as usize;
const SCHEDULE_TASK: &str = "synthetic-task-00";
/// The histories of (c): the rounds of the pairs' runs before their latest one, and the capture
/// records after it.
const SHORT_HISTORY: (u64, u64) = (2, 1_000);
const LONG_HISTORY: (u64, u64) = (8, 4_000);
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
/// The pages and the look back of `actingd suspended`.
const REPORT_PAGE_ROWS: usize = 256;
const REPORT_LOOK_BACK_ROWS: usize = 64;

/// A root with [`RUNS`] runs of one policy task, its writer closed: the sequences of their dispatch
/// intents, newest first.
fn root_with_runs() -> (TempDir, Arc<RuntimeDatabase>, Vec<u64>) {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let mut intents = (0..RUNS)
        .map(|_| records.whole_run(instance, PACKAGE)[0].sequence())
        .collect::<Vec<_>>();
    ledger.close().expect("close the writer");
    intents.reverse();
    (dir, database, intents)
}

/// A reader of `database` whose opening no deadline stops; the fake clock it was opened under is
/// dropped, so that the next one armed counts the reads alone.
fn reader(database: &Arc<RuntimeDatabase>, check_vm_steps: u32) -> LedgerReportReader {
    let clock = LedgerReadClock::arm(u64::MAX);
    let reader =
        LedgerReportReader::open(Arc::clone(database), &[], clock.deadline(), check_vm_steps)
            .expect("the opening")
            .expect("a deadline that never passes");
    drop(clock);
    reader
}

/// Every dispatch intent of the root, newest first.
fn intents_walk() -> LedgerReportWalk {
    LedgerReportWalk {
        event_type: EventType::PolicyDispatchIntent,
        after: 0,
        through: u64::MAX,
        order: LedgerReportOrder::NewestFirst,
        page_rows: PAGE_ROWS,
    }
}

/// One walk of the dispatch intents under a deadline that passes after `ahead` looks: the
/// sequences of the records it handed on, how it ended and the looks it took.
fn walked(reader: &LedgerReportReader, ahead: u64) -> (Vec<u64>, LedgerReportEnd, u64) {
    let clock = LedgerReadClock::arm(ahead);
    let mut read = Vec::new();
    let end = reader
        .walk(&intents_walk(), &mut |page| {
            read.extend(page.iter().map(PersistedEvent::sequence));
            true
        })
        .expect("a walk its deadline stops is no error");
    let looks = clock.looks();
    drop(clock);
    (read, end, looks)
}

#[test]
fn report_read_a_every_statement_is_an_index_read_without_a_sort() {
    let query = EventQuery {
        event_types: vec![EventType::TaskFailed, EventType::RuntimeFailed],
        run_id: Some(
            serde_json::from_str("\"run_000000000000000000000000000000c1\"").expect("a run id"),
        ),
        ..EventQuery::default()
    };
    let (run_records, _) =
        history_statement(&HistorySelection::of(&query), None, (0, 9), PAGE_ROWS)
            .expect("a run's statement");
    let type_index =
        "USING INDEX ledger_view_index_type_v1 (event_type=? AND sequence>? AND sequence<?)";
    for (statement, step) in [
        (
            walk_statement(LedgerReportOrder::NewestFirst, PAGE_ROWS),
            type_index,
        ),
        (
            walk_statement(LedgerReportOrder::OldestFirst, PAGE_ROWS),
            type_index,
        ),
        (
            INDEX_ROWS.to_owned(),
            "SEARCH i USING PRIMARY KEY (role=? AND key>? AND key<?)",
        ),
        (TASK_DISPATCHES.to_owned(), "ledger_run_facts_key"),
        (run_records, "ledger_links_run"),
        // The run's index holds every column the statement reads of its table, so SQLite names it a
        // covering one.
        (
            newest_run_statement(),
            "INDEX ledger_links_run (run_id=? AND sequence>? AND sequence<?)",
        ),
    ] {
        let check = check_plan(&statement);
        assert!(check.violations.is_empty(), "{statement}: {check:?}");
        assert!(
            check.plan.iter().any(|line| line.contains(step)),
            "{statement}: {check:?}"
        );
        assert!(
            !check.plan.iter().any(|line| line.contains(SORT)),
            "{statement}: {check:?}"
        );
    }
    // The records at given sequences: each by the table's key; at most a page of them is ordered.
    let at = check_plan(&at_statement(3));
    assert!(
        at.violations.is_empty()
            && at
                .plan
                .iter()
                .any(|line| line.contains("SEARCH ledger_events USING INTEGER PRIMARY KEY")),
        "{at:?}"
    );
}

#[test]
fn report_read_b_a_deadline_inside_a_statement_keeps_the_pages_before_it() {
    let (_dir, database, intents) = root_with_runs();
    let reader = reader(&database, CHECK_VM_STEPS);
    let (whole, end, looks) = walked(&reader, u64::MAX);
    assert_eq!((&whole, end), (&intents, LedgerReportEnd::Whole));
    let (between_rows, _, looks_between_rows) =
        walked(&self::reader(&database, 1_000_000), u64::MAX);
    assert_eq!(between_rows, intents, "the same rows");
    assert!(
        looks > looks_between_rows,
        "the clock is looked at inside the statements too: {looks} looks, {looks_between_rows} \
         between rows alone"
    );

    let mut longest = 0;
    for ahead in 0..looks {
        let (read, end, taken) = walked(&reader, ahead);
        assert_eq!(end, LedgerReportEnd::DeadlinePassed, "{ahead} of {looks}");
        assert_eq!(
            taken,
            ahead + 1,
            "the look at which the deadline passed is the last one"
        );
        assert!(
            intents.starts_with(&read) && read.len().is_multiple_of(PAGE_ROWS),
            "{ahead} of {looks}: whole pages, newest first: {read:?}"
        );
        assert!(
            read.len() >= longest,
            "a later deadline keeps at least as much: {read:?}"
        );
        longest = read.len();
    }
    assert_eq!(longest, 2 * PAGE_ROWS, "two whole pages before the last");

    // An opening its deadline stops answers no reader, and no error.
    let clock = LedgerReadClock::arm(u64::MAX);
    let opened = LedgerReportReader::open(
        Arc::clone(&database),
        &[(LedgerIndexRole::State, "decision_memory/")],
        clock.deadline(),
        CHECK_VM_STEPS,
    );
    assert!(opened.expect("the opening").is_some());
    let looks = clock.looks();
    drop(clock);
    for ahead in 0..looks {
        let clock = LedgerReadClock::arm(ahead);
        let opened = LedgerReportReader::open(
            Arc::clone(&database),
            &[(LedgerIndexRole::State, "decision_memory/")],
            clock.deadline(),
            CHECK_VM_STEPS,
        )
        .expect("an opening its deadline stops is no error");
        assert!(opened.is_none(), "{ahead} of {looks}");
        assert_eq!(clock.looks(), ahead + 1, "{ahead} of {looks}");
        drop(clock);
    }
}

/// What the reads of a report cost on one root of (c), and the records of the scheduler it holds, by
/// type.
struct ReportReads {
    steps: u64,
    records: usize,
    scheduled: BTreeMap<String, u64>,
}

/// The reads a report makes of a root whose pairs ran `earlier_rounds` times before their latest run
/// and whose ledger goes on with `later_records` capture records: the pairs' value records, the
/// planning signals back to the latest start, one task's dispatches with their records and one run's
/// own records.
fn reads_of((earlier_rounds, later_records): (u64, u64)) -> ReportReads {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    ledger.close().expect("close the writer");
    let instance = |index: u64| SyntheticInstance {
        alias: format!("fixture-instance-{index:02}"),
        instance_id: serde_json::from_str(&format!("\"instance_{index:032x}\""))
            .expect("a fixture instance id"),
    };
    let scheduled = write_synthetic_schedule(
        &database,
        &SyntheticScheduleSpec {
            instances: (1..=SCHEDULE_INSTANCES).map(instance).collect(),
            tasks: SCHEDULE_TASKS,
            rounds: earlier_rounds + 1,
            started_at_unix_ms: AT_MS,
            round_interval_ms: WEEK_MS,
        },
    )
    .expect("the scheduled runs");
    let mut spec = SyntheticLedgerSpec::new(
        later_records,
        vec![SyntheticInstance {
            alias: "fixture-instance-c".to_owned(),
            instance_id: serde_json::from_str(INSTANCE_ID).expect("a fixture instance id"),
        }],
    );
    spec.first_timestamp_unix_ms = AT_MS + 60_000;
    let head = write_synthetic_ledger(&database, &spec)
        .expect("the synthetic history")
        .head_sequence;

    let clock = LedgerReadClock::arm(u64::MAX);
    let counter = LedgerReadCounter::start();
    let reader = LedgerReportReader::open(
        Arc::clone(&database),
        &[
            (LedgerIndexRole::State, "decision_memory/"),
            (LedgerIndexRole::Lifecycle, "last_start"),
        ],
        clock.deadline(),
        DEFAULT_REPORT_CHECK_VM_STEPS,
    )
    .expect("the opening")
    .expect("a deadline that never passes");
    assert_eq!(reader.head_sequence(), head);
    let started = reader
        .index_records(LedgerIndexRole::Lifecycle, "last_start")
        .expect("the latest start")
        .rows[0]
        .event
        .sequence();
    // The value records are the latest round's alone, more than one chunk of them (`at`).
    let pairs = reader
        .index_records(LedgerIndexRole::State, "decision_memory/")
        .expect("the pairs' value records");
    assert_eq!(
        (pairs.rows.len(), pairs.end),
        (SCHEDULE_PAIRS, LedgerReportEnd::Whole)
    );
    assert!(
        pairs.rows.iter().all(|row| row.event.sequence() > started)
            && pairs
                .rows
                .is_sorted_by_key(|row| Reverse(row.event.sequence())),
        "the newest of each pair, newest first"
    );
    // The signals, page by page back to the first page that holds none since the start.
    let mut since_the_start = 0;
    let end = reader
        .walk(
            &LedgerReportWalk {
                event_type: EventType::PolicyPlanningSignalObserved,
                after: 0,
                through: head,
                order: LedgerReportOrder::NewestFirst,
                page_rows: REPORT_PAGE_ROWS,
            },
            &mut |page| {
                let of_the_start = page
                    .iter()
                    .filter(|event| event.sequence() > started)
                    .count();
                since_the_start += of_the_start;
                of_the_start > 0
            },
        )
        .expect("the signals");
    assert_eq!(
        (since_the_start, end),
        (SCHEDULE_PAIRS, LedgerReportEnd::Whole)
    );
    let dispatches = reader
        .task_dispatches(SCHEDULE_TASK, head + 1, REPORT_LOOK_BACK_ROWS)
        .expect("the task's dispatches")
        .expect("the index reaches the head");
    assert_eq!(
        (dispatches.sequences.len(), dispatches.whole),
        (REPORT_LOOK_BACK_ROWS, true)
    );
    let records = reader.at(&dispatches.sequences).expect("the records").rows;
    assert_eq!(records.len(), REPORT_LOOK_BACK_ROWS);
    let newest = records
        .iter()
        .max_by_key(|event| event.sequence())
        .expect("the newest dispatch");
    let run_id = *newest.links().run_id().expect("its run");
    let terminal = reader
        .linked_records(
            LedgerReportLink::Run(run_id),
            &[EventType::TaskCompleted, EventType::TaskFailed],
            (newest.sequence(), head),
        )
        .expect("the run's records")
        .expect("read whole");
    assert_eq!(terminal.len(), 1, "{terminal:?}");
    assert!(
        reader
            .newest_run_record(run_id, EventType::PolicyExecutionRecorded, (0, head))
            .expect("the run's execution record")
            .expect("read whole")
            .is_some_and(|execution| execution.sequence() > terminal[0].sequence())
    );
    let read = ReportReads {
        steps: counter.vm_steps(),
        records: counter.sequences_read().events.len(),
        scheduled: scheduled.record_types,
    };
    drop(counter);
    drop(clock);
    read
}

#[test]
fn report_read_c_the_steps_do_not_follow_the_history() {
    let short = reads_of(SHORT_HISTORY);
    let long = reads_of(LONG_HISTORY);
    // What a read by type alone would read grows with the pairs' earlier runs.
    for scanned in [
        "policy.dispatch_intent",
        "policy.dispatch_admitted",
        "policy.execution_recorded",
        "policy.control_state_recorded",
        "policy.planning_signal_observed",
        "task.failed",
    ] {
        assert_eq!(
            long.scheduled[scanned],
            short.scheduled[scanned] * (LONG_HISTORY.0 + 1) / (SHORT_HISTORY.0 + 1),
            "setup: {scanned}"
        );
    }
    assert_eq!(long.records, short.records, "the same records are read");
    assert!(
        long.steps * 2 <= short.steps * 3,
        "four times the history: {} steps against {}",
        long.steps,
        short.steps
    );
}

#[test]
fn report_read_d_a_reader_stays_at_the_head_it_pinned() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let first = records.whole_run(instance, PACKAGE);
    let reader = reader(&database, CHECK_VM_STEPS);
    let head = reader.head_sequence();
    assert_eq!(head, first[3].sequence());
    assert_eq!(reader.head_time_unix_ms(), Some(AT_MS));

    let second = records.whole_run(instance, PACKAGE);
    assert!(second[0].sequence() > head);
    let (read, end, _) = walked(&reader, u64::MAX);
    assert_eq!(
        (read, end),
        (vec![first[0].sequence()], LedgerReportEnd::Whole)
    );
    ledger.close().expect("close the writer");
}

#[test]
fn report_read_e_a_tasks_dispatches_come_from_the_run_index_and_say_what_it_lacks() {
    let (_dir, database, intents) = root_with_runs();
    let clock = LedgerReadClock::arm(u64::MAX);
    let open = || {
        LedgerReportReader::open(Arc::clone(&database), &[], clock.deadline(), CHECK_VM_STEPS)
            .expect("the opening")
            .expect("a deadline that never passes")
    };
    let whole = open();
    assert_eq!(
        whole
            .task_dispatches(POLICY_TASK, intents[0], 3)
            .expect("the dispatches before the newest"),
        Some(LedgerTaskDispatches {
            sequences: intents[1..4].to_vec(),
            whole: true,
        })
    );
    assert_eq!(
        whole
            .task_dispatches("neutral.other", intents[0], 3)
            .expect("another task's"),
        Some(LedgerTaskDispatches {
            sequences: Vec::new(),
            whole: true,
        }),
        "the index holds the whole history, so there is none"
    );

    // An index that starts after the sixth newest run names the runs it holds and says that an
    // earlier one may be missing; where it holds as many as were asked for, none is.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET from_sequence={}",
            encode(intents[5])
        ),
    );
    let partial = open();
    assert_eq!(
        partial
            .task_dispatches(POLICY_TASK, intents[0], RUNS)
            .expect("the dispatches the index holds"),
        Some(LedgerTaskDispatches {
            sequences: intents[1..6].to_vec(),
            whole: false,
        })
    );
    assert!(
        partial
            .task_dispatches(POLICY_TASK, intents[0], 2)
            .expect("two of them")
            .is_some_and(|dispatches| dispatches.whole)
    );
    drop(clock);
}

#[test]
fn report_read_f_an_index_that_ends_before_the_bound_answers_no_dispatch() {
    let (_dir, database, intents) = root_with_runs();
    let reader = reader(&database, CHECK_VM_STEPS);
    let clock = LedgerReadClock::arm(u64::MAX);
    // The index ends between two dispatches: it holds the third newest and not the second.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(intents[2])
        ),
    );
    assert_eq!(
        reader
            .task_dispatches(POLICY_TASK, intents[0], 3)
            .expect("the dispatches before the newest"),
        None,
        "the second newest is missing, so the third is not told in its place"
    );
    assert_eq!(
        reader
            .task_dispatches(POLICY_TASK, intents[2] + 2, 3)
            .expect("one record past its end"),
        None
    );
    assert_eq!(
        reader
            .task_dispatches(POLICY_TASK, intents[2] + 1, 3)
            .expect("the dispatches through its end"),
        Some(LedgerTaskDispatches {
            sequences: intents[2..5].to_vec(),
            whole: true,
        })
    );

    // The fill resets an index the scrub found wrong, while the reader is open: every row goes.
    doctor(
        &database,
        &format!(
            "DELETE FROM ledger_run_facts;
            UPDATE ledger_run_facts_extent SET from_sequence={},through_sequence={}",
            encode(reader.head_sequence() + 1),
            encode(reader.head_sequence())
        ),
    );
    assert_eq!(
        reader
            .task_dispatches(POLICY_TASK, intents[0], 3)
            .expect("the dispatches of an empty index"),
        Some(LedgerTaskDispatches {
            sequences: Vec::new(),
            whole: false,
        }),
        "no dispatch is read, and that is not that there is none"
    );
    drop(clock);
}
