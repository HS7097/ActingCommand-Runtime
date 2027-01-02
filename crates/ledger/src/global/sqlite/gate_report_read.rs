// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.205 (`contracts/ledger-store.md`, "A report's reads"): the reads of a report that
// answers by its deadline with what it read (`LedgerReportReader`, `actingd suspended`).
// - (a) every statement is driven by an index with a key or a sequence bound, and none sorts the
//   rows it selects (but for a list of at most a page of sequences, ordered as it is read);
// - (b) the deadline is looked at inside a statement: wherever it passes, the next look stops the
//   read, the pages read before it are kept and the read says it is not whole; an opening it stops
//   answers no reader;
// - (c) four times the history behind the same policy records costs the same reads no more than
//   half as many SQLite steps again, and the same rows;
// - (d) a reader stays at the head it pinned, whatever the writer commits after;
// - (e) a policy task's dispatches come from the run index, newest first, and a reader is told when
//   the index does not hold the whole history.
//
// Real formal SQLite roots. The deadline is the fake read clock's (`LedgerReadClock`), which passes
// after a number of looks; the work is counted in SQLite steps and rows. No sleep, no wall clock.

use super::super::gate_468_s1::{AT_MS, PACKAGE, POLICY_TASK, Records, doctor, formal_root};
use super::super::plan_check::check_plan;
use super::*;
use crate::{
    LedgerReadClock, LedgerReadCounter, SyntheticInstance, SyntheticLedgerSpec,
    write_synthetic_ledger,
};
use tempfile::TempDir;

/// The step SQLite adds when it sorts rows for an ORDER BY.
const SORT: &str = "USE TEMP B-TREE";
const INSTANCE_ID: &str = "\"instance_000000000000000000000000000000c1\"";
/// The runs of the fixture, each with one dispatch intent, and the rows of one page of a walk.
const RUNS: usize = 10;
const PAGE_ROWS: usize = 4;
/// The steps between two looks at the deadline: far fewer than one page's statement takes.
const CHECK_VM_STEPS: u32 = 5;
/// The histories of (c): the records written behind the same runs.
const SHORT_HISTORY: u64 = 3_000;
const LONG_HISTORY: u64 = 12_000;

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
        (
            newest_run_statement(),
            "SEARCH l USING INDEX ledger_links_run (run_id=? AND sequence>? AND sequence<?)",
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

/// The reads a report makes of the runs of a root with `history` synthetic records behind them: the
/// SQLite steps, and the sequences of the event rows read.
fn reads_behind(history: u64) -> (u64, usize) {
    let (_dir, database, intents) = root_with_runs();
    let mut spec = SyntheticLedgerSpec::new(
        history,
        vec![SyntheticInstance {
            alias: "fixture-instance-c".to_owned(),
            instance_id: serde_json::from_str(INSTANCE_ID).expect("a fixture instance id"),
        }],
    );
    spec.first_timestamp_unix_ms = AT_MS + 1_000;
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
    let mut walked = Vec::new();
    reader
        .walk(&intents_walk(), &mut |page| {
            walked.extend(page);
            true
        })
        .expect("the walk");
    assert_eq!(
        walked
            .iter()
            .map(PersistedEvent::sequence)
            .collect::<Vec<_>>(),
        intents
    );
    let dispatches = reader
        .task_dispatches(POLICY_TASK, head + 1, RUNS)
        .expect("the task's dispatches");
    assert_eq!(dispatches.sequences, intents);
    assert_eq!(
        reader
            .at(&dispatches.sequences)
            .expect("the records")
            .rows
            .len(),
        RUNS
    );
    let run_id = *walked[0].links().run_id().expect("the newest run");
    let run = LedgerReportLink::Run(run_id);
    let terminal = reader
        .linked_records(run, &[EventType::TaskCompleted], (intents[0], head))
        .expect("the run's records")
        .expect("read whole");
    assert_eq!(terminal.len(), 1, "{terminal:?}");
    assert_eq!(
        reader
            .newest_run_record(run_id, EventType::TaskCompleted, (0, head))
            .expect("the run's newest terminal")
            .expect("read whole"),
        terminal.first().cloned()
    );
    let read = (counter.vm_steps(), counter.sequences_read().events.len());
    drop(counter);
    drop(clock);
    read
}

#[test]
fn report_read_c_the_steps_do_not_follow_the_history() {
    let (short_steps, short_rows) = reads_behind(SHORT_HISTORY);
    let (long_steps, long_rows) = reads_behind(LONG_HISTORY);
    assert_eq!(long_rows, short_rows, "the same records are read");
    assert!(
        long_steps * 2 <= short_steps * 3,
        "four times the history: {long_steps} steps against {short_steps}"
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
        LedgerTaskDispatches {
            sequences: intents[1..4].to_vec(),
            whole: true,
        }
    );
    assert_eq!(
        whole
            .task_dispatches("neutral.other", intents[0], 3)
            .expect("another task's"),
        LedgerTaskDispatches {
            sequences: Vec::new(),
            whole: true,
        },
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
        LedgerTaskDispatches {
            sequences: intents[1..6].to_vec(),
            whole: false,
        }
    );
    assert!(
        partial
            .task_dispatches(POLICY_TASK, intents[0], 2)
            .expect("two of them")
            .whole
    );
    drop(clock);
}
