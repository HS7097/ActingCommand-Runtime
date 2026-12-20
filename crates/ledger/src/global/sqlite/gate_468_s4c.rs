// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S4c (`contracts/global-ledger-query.md`, "QueryRuns by the run index"; the
// coordinator's ruling of 12-20): a `QueryRuns` page with `task_prefix` or `package_prefix`, on a
// run index that starts at 1, finds its runs by the key index when the prefix's key rows are fewer
// than the window's rows of the index, and by the window's rows otherwise; both give the same rows.
// - (a) On a ledger of several instances, packages and policy tasks, runs by hand and scheduled
//   (one stopped in its entry phase before a later run, one in its entry phase on an instance whose
//   window holds no admission, one dispatched before the window, one admitted before it whose
//   terminal is in it, one whose intent links no instance, one admitted after the window), a page
//   with a task prefix, a package prefix or both, on every instance or on one, paged to its end in
//   pages of 100, 1, 2 and 3 rows, gives in order the rows the window's pages without a prefix give
//   that the prefixes keep, each page within its size and complete; the key route answers the
//   prefixes on every instance.
// - (b) Ten times the runs no prefix matches leave the rows of the run index, the records, the link
//   rows and the statements a page with a prefix reads the same, its walk on the instance whose
//   window holds no admission among them (the window's count reads one row, whatever it counts).
// - (c) A bound the window's rows are past and the key rows are not answers by the key route; one
//   the key rows are past and the window's rows are not answers by the window's rows; one both are
//   past refuses the page, `query_runs_window_too_wide`, with both counts. Without a prefix the
//   bound is the window's rows', as before.
// - (d) Walks that read more rows than the window holds beyond the key rows leave the key route: the
//   page answers from the window's rows, the same rows; with the window's rows past the bound too,
//   it is refused with the same code.
// - (e) On an index that does not start at 1 a page with a prefix reads as before: a scheduled run
//   whose dispatch intent is below the index's start and whose admission is at it is listed by its
//   policy task id.
// - (f) Every statement the key route adds passes the plan rule, through the index it names.
//
// Real formal SQLite roots; fixed timestamps, no clock, no sleep.

use super::gate_468_s1::{doctor, formal_root, rows as index_rows};
use super::gate_468_s4a::{
    MAIN, MAIN_PREFIX, OTHER_TASK, PAGE_ROWS, POLICY_TASK, Records, Run, SIDE, SINCE, T, UNTIL,
    complete, joined_pages, request, whole_page, whole_run,
};
use super::plan_check::check_plan;
use super::query_runs::{self, Route};
use super::run_facts::KEYED_STATEMENTS;
use super::*;
use crate::LedgerReadCounter;
use crate::global::GlobalLedger;
use actingcommand_contract::{
    IssuedInstanceId, QueryRunsCoverage, QueryRunsCoverageState, QueryRunsPage, QueryRunsRequest,
    QueryRunsRow, RequestId, TaskOutcome,
};
use std::collections::BTreeSet;

// A task prefix of the policy task alone, and one of both policy tasks.
const POLICY_PREFIX: &str = "neutral.daily.c";
const TASKS_PREFIX: &str = "neutral.daily.";
// A package prefix of the side package.
const SIDE_PREFIX: &str = "neutral.s";

/// A whole scheduled run on `instance` of the policy task `task` with its main admission of
/// `package`.
fn scheduled_run(records: &Records<'_>, instance: IssuedInstanceId, task: &str, package: &str) {
    let run = records.run(instance);
    records.intent(records.tick(), run.intent.clone(), task);
    records.scheduled(records.tick(), &run);
    records.entry(records.tick(), &run);
    records.admitted(records.tick(), &run, package);
    records.started(records.tick(), &run);
    records.ended(records.tick(), &run, TaskOutcome::Success);
}

/// A run by hand on `instance` that fails at its entry check, before any admission.
fn failing_run(records: &Records<'_>, instance: IssuedInstanceId) {
    let run = records.run(instance);
    records.by_hand(records.tick(), &run);
    records.entry(records.tick(), &run);
    records.ended(records.tick(), &run, TaskOutcome::Failure);
}

/// The ledger of (a) and (b): its records, its instances, and the run of A.
struct Fixture<'a> {
    records: Records<'a>,
    x: IssuedInstanceId,
    y: IssuedInstanceId,
    z: IssuedInstanceId,
    a: IssuedInstanceId,
    w: IssuedInstanceId,
    /// A's scheduled run, dispatched before the window and in its entry phase in it.
    spanning: Run,
}

/// Appends the runs every prefix of (a) and (b) is asked about:
/// - before the window: a whole scheduled run of the policy task on X; a whole run by hand on A;
///   on Y a scheduled run of the policy task admitted before the window; on Z a dispatch intent of
///   the policy task; on A one, and its run's receipt;
/// - in the window: A's run in its entry phase (A's window holds no admission); Z's run whole; on X
///   two whole scheduled runs of the policy task, a whole run by hand of the main package, a whole
///   scheduled run of the other policy task, a run by hand that fails at its entry check, a
///   scheduled run of the policy task stopped in its entry phase and a whole run by hand of the
///   side package after it; Y's run ends; on Y a scheduled run of the policy task whose intent
///   links no instance.
fn matched_runs(ledger: &GlobalLedger) -> Fixture<'_> {
    let records = Records::new(ledger, T);
    let x = records.instance();
    let y = records.instance();
    let z = records.instance();
    let a = records.instance();
    let w = records.instance();
    scheduled_run(&records, x, POLICY_TASK, MAIN);
    whole_run(&records, a, SIDE);
    let crossing_y = records.run(y);
    records.intent(records.tick(), crossing_y.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &crossing_y);
    records.entry(records.tick(), &crossing_y);
    records.admitted(records.tick(), &crossing_y, MAIN);
    records.started(records.tick(), &crossing_y);
    let crossing_z = records.run(z);
    records.intent(records.tick(), crossing_z.intent.clone(), POLICY_TASK);
    let spanning = records.run(a);
    records.intent(records.tick(), spanning.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &spanning);
    records.set_time(SINCE);
    records.entry(records.tick(), &spanning);
    records.entry(records.tick(), &spanning);
    records.scheduled(records.tick(), &crossing_z);
    records.entry(records.tick(), &crossing_z);
    records.admitted(records.tick(), &crossing_z, MAIN);
    records.started(records.tick(), &crossing_z);
    records.ended(records.tick(), &crossing_z, TaskOutcome::Success);
    scheduled_run(&records, x, POLICY_TASK, MAIN);
    scheduled_run(&records, x, POLICY_TASK, MAIN);
    whole_run(&records, x, MAIN);
    scheduled_run(&records, x, OTHER_TASK, SIDE);
    failing_run(&records, x);
    let stopped = records.run(x);
    records.intent(records.tick(), stopped.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &stopped);
    records.entry(records.tick(), &stopped);
    whole_run(&records, x, SIDE);
    records.ended(records.tick(), &crossing_y, TaskOutcome::Success);
    let unplaced = records.run(y);
    records.intent(
        records.tick(),
        unplaced.intent_unplaced.clone(),
        POLICY_TASK,
    );
    records.scheduled(records.tick(), &unplaced);
    records.entry(records.tick(), &unplaced);
    records.admitted(records.tick(), &unplaced, SIDE);
    records.ended(records.tick(), &unplaced, TaskOutcome::Success);
    Fixture {
        records,
        x,
        y,
        z,
        a,
        w,
        spanning,
    }
}

/// Runs in the window that no prefix the gate asks with on every instance matches, on X, Y and W: a
/// whole run by hand of the side package, a whole scheduled run of the other policy task and a run
/// by hand that fails at its entry check.
fn unmatched_runs(fixture: &Fixture<'_>) {
    let records = &fixture.records;
    whole_run(records, fixture.y, SIDE);
    scheduled_run(records, fixture.w, OTHER_TASK, SIDE);
    failing_run(records, fixture.x);
}

/// On Z a run by hand of the main package whose entry check is in the window and whose admission
/// and terminal are at its end: the fixture's last records.
fn late_run(fixture: &Fixture<'_>) {
    let records = &fixture.records;
    let late = records.run(fixture.z);
    records.by_hand(records.tick(), &late);
    records.entry(records.tick(), &late);
    records.set_time(UNTIL - 1);
    records.admitted(records.tick(), &late, MAIN);
    records.ended(records.tick(), &late, TaskOutcome::Success);
}

/// Whether `value` starts with `prefix`, byte for byte, or no prefix is asked for.
fn kept(prefix: Option<&str>, value: Option<&str>) -> bool {
    match (prefix, value) {
        (None, _) => true,
        (Some(prefix), Some(value)) => value.starts_with(prefix),
        (Some(_), None) => false,
    }
}

/// The rows the pages of `asked` without its prefixes give, the window paged to its end, that its
/// prefixes keep, in their order.
fn oracle(database: &RuntimeDatabase, head: u64, asked: &QueryRunsRequest) -> Vec<QueryRunsRow> {
    let unfiltered = QueryRunsRequest {
        cursor: None,
        limit: 100,
        task_prefix: None,
        package_prefix: None,
        ..asked.clone()
    };
    let (rows, _) = joined_pages(database, head, &unfiltered);
    rows.into_iter()
        .filter(|row| {
            kept(asked.task_prefix.as_deref(), row.catalog_task_id.as_deref())
                && kept(
                    asked.package_prefix.as_deref(),
                    row.status.package_label.as_deref(),
                )
        })
        .collect()
}

/// `asked`'s pages to their end, each read without a budget, under `coverage` and within its size:
/// their rows joined, and the route of each.
fn paged(
    database: &RuntimeDatabase,
    head: u64,
    asked: &QueryRunsRequest,
    coverage: &QueryRunsCoverage,
) -> (Vec<QueryRunsRow>, Vec<Route>) {
    let mut rows = Vec::new();
    let mut routes = Vec::new();
    let mut cursor = None;
    for _ in 0..256 {
        let page = whole_page(
            database,
            head,
            &QueryRunsRequest {
                cursor,
                ..asked.clone()
            },
        );
        routes.push(query_runs::take_route().expect("the page's route"));
        assert_eq!(&page.coverage, coverage, "{asked:?}");
        assert!(page.rows.len() <= usize::from(asked.limit), "{page:?}");
        rows.extend(page.rows);
        cursor = page.next;
        if cursor.is_none() {
            return (rows, routes);
        }
    }
    panic!("the pages of {asked:?} do not end");
}

/// A first page on every instance with `task_prefix` and `package_prefix`.
fn prefixed(task: Option<&str>, package: Option<&str>) -> QueryRunsRequest {
    QueryRunsRequest {
        task_prefix: task.map(str::to_owned),
        package_prefix: package.map(str::to_owned),
        ..request(100)
    }
}

#[test]
fn s4c_a_with_a_prefix_the_rows_paged_to_the_end_are_the_windows_rows_the_prefix_keeps() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let fixture = matched_runs(&ledger);
    for _ in 0..2 {
        unmatched_runs(&fixture);
    }
    late_run(&fixture);
    let head = ledger.latest_sequence().expect("head");
    let on = |instance: IssuedInstanceId, asked: QueryRunsRequest| QueryRunsRequest {
        instance_id: Some(*instance.transport()),
        ..asked
    };
    // On every instance the key route answers; on one, whichever reads less.
    let every = [
        prefixed(Some(POLICY_PREFIX), None),
        prefixed(None, Some(MAIN_PREFIX)),
        prefixed(Some(POLICY_PREFIX), Some(MAIN_PREFIX)),
        prefixed(Some(TASKS_PREFIX), None),
        prefixed(None, Some(SIDE_PREFIX)),
    ];
    let one = [
        on(fixture.x, prefixed(Some(POLICY_PREFIX), None)),
        on(fixture.y, prefixed(None, Some(MAIN_PREFIX))),
        on(fixture.y, prefixed(Some(POLICY_PREFIX), None)),
        on(fixture.z, prefixed(None, Some(MAIN_PREFIX))),
        on(fixture.a, prefixed(Some(POLICY_PREFIX), None)),
        on(fixture.w, prefixed(Some(TASKS_PREFIX), Some(SIDE_PREFIX))),
    ];
    let mut listed = 0;
    for (keyed, asked) in every
        .iter()
        .map(|asked| (true, asked))
        .chain(one.iter().map(|asked| (false, asked)))
    {
        let whole = oracle(&database, head, asked);
        listed += whole.len();
        for limit in [100, 1, 2, 3] {
            let asked = QueryRunsRequest {
                limit,
                ..asked.clone()
            };
            let (rows, routes) = paged(&database, head, &asked, &complete());
            assert_eq!(rows, whole, "{asked:?}");
            if keyed {
                assert!(
                    routes.iter().all(|route| *route == Route::Keys),
                    "{asked:?}: {routes:?}"
                );
            }
        }
    }
    assert!(listed > 0, "the prefixes keep rows");
    // The run in its entry phase on A, dispatched before the window, is listed by its policy task.
    let spanning = fixture.spanning.identity.request_id;
    assert!(
        oracle(&database, head, &every[0])
            .iter()
            .any(|row| row.status.request_id == spanning),
        "A's run is listed"
    );
    ledger.close().expect("close the writer");
}

/// What one page read and gave: its statements, the rows of the run index and of the other tables
/// beside the ledger's three, the records and link rows it read, its runs by their requests, and
/// its route.
#[derive(Debug, PartialEq, Eq)]
struct Reads {
    statements: u64,
    index_rows: u64,
    events: BTreeSet<u64>,
    links: BTreeSet<u64>,
    runs: Vec<RequestId>,
    route: Option<Route>,
}

fn reads(database: &RuntimeDatabase, head: u64, asked: &QueryRunsRequest) -> Reads {
    let counter = LedgerReadCounter::start();
    let page = whole_page(database, head, asked);
    let route = query_runs::take_route();
    let read = counter.sequences_read();
    Reads {
        statements: counter.statements(),
        index_rows: counter.counts().other_rows,
        events: read.events,
        links: read.links,
        runs: page.rows.iter().map(|row| row.status.request_id).collect(),
        route,
    }
}

#[test]
fn s4c_b_ten_times_the_runs_no_prefix_matches_add_nothing_a_page_with_a_prefix_reads() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let fixture = matched_runs(&ledger);
    unmatched_runs(&fixture);
    let open = |asked: QueryRunsRequest| QueryRunsRequest {
        until_unix_ms: None,
        ..asked
    };
    let asks = [
        open(prefixed(Some(POLICY_PREFIX), None)),
        open(prefixed(None, Some(MAIN_PREFIX))),
        open(prefixed(Some(POLICY_PREFIX), Some(MAIN_PREFIX))),
    ];
    let head = ledger.latest_sequence().expect("head");
    let before = asks
        .iter()
        .map(|asked| reads(&database, head, asked))
        .collect::<Vec<_>>();
    // A's run, in its entry phase, is listed: the key route read A's rows after its entry facts
    // to know that no run of A is met by its admission after it.
    assert!(
        before[0]
            .runs
            .contains(&fixture.spanning.identity.request_id),
        "{before:?}"
    );
    for read in &before {
        assert_eq!(read.route, Some(Route::Keys), "{read:?}");
        assert!(!read.runs.is_empty(), "{read:?}");
    }

    for _ in 1..10 {
        unmatched_runs(&fixture);
    }
    let head = ledger.latest_sequence().expect("head");
    let after = asks
        .iter()
        .map(|asked| reads(&database, head, asked))
        .collect::<Vec<_>>();
    let a = views::key(fixture.a.transport()).expect("A's canonical text");
    ledger.close().expect("close the writer");
    assert_eq!(after, before, "ten times the runs no prefix matches");
    // A's window holds no admission.
    assert!(
        index_rows(&database)
            .iter()
            .filter(|row| row.instance.as_deref() == Some(a.as_str()) && row.kind == "admitted")
            .all(|row| row.at < SINCE),
        "no admission of A in the window"
    );
}

/// One page read as the Runtime reads it, the window's rows of the run index bounded by `limit`, at
/// `head`, in one read transaction of a read-only connection of its own, without a budget.
fn bounded_page(
    database: &RuntimeDatabase,
    head: u64,
    asked: &QueryRunsRequest,
    limit: u64,
) -> GlobalLedgerResult<QueryRunsPage> {
    let operation = LedgerLocation::QueryLedgerRuns.location();
    let work = ReadWork::unbounded();
    let mut connection = database
        .read_snapshot_connection(operation)
        .expect("a read-only connection");
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .expect("a read transaction");
    work.exempt(true);
    let page = StatementGuard::install(&transaction, &work, operation).and_then(|guard| {
        let page = query_runs::read_runs_within(
            database,
            &transaction,
            asked,
            head,
            (&work, PAGE_ROWS),
            Some(limit),
        );
        guard.remove(operation).and(page)
    });
    work.exempt(false);
    transaction.commit().expect("end the read");
    page
}

/// A refusal's code, operation, detail and whether it is fatal.
type Refusal<'a> = (&'static str, &'static str, Option<&'a str>, bool);

fn refused(error: &GlobalLedgerError) -> Refusal<'_> {
    (
        error.code(),
        error.operation(),
        error.detail(),
        error.is_fatal(),
    )
}

/// The rows of the index whose kind is `kind` and whose key starts with `prefix`.
fn key_rows(database: &RuntimeDatabase, kind: &str, prefix: &str) -> u64 {
    let rows = index_rows(database)
        .iter()
        .filter(|row| {
            row.kind == kind
                && row
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with(prefix))
        })
        .count();
    u64::try_from(rows).expect("a count")
}

#[test]
fn s4c_c_only_a_page_both_counts_of_which_are_past_the_bound_is_refused() {
    // The window's rows past the bound, the key rows not: the key route answers.
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let fixture = matched_runs(&ledger);
    unmatched_runs(&fixture);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    let asked = prefixed(Some(POLICY_PREFIX), None);
    let bound = key_rows(&database, "dispatch", POLICY_PREFIX);
    let page = bounded_page(&database, head, &asked, bound).expect("the key rows are within it");
    assert_eq!(query_runs::take_route(), Some(Route::Keys));
    assert_eq!(page.next, None);
    assert_eq!(page.rows, oracle(&database, head, &asked));
    // Without a prefix the window's rows alone are counted, as before.
    let error = bounded_page(&database, head, &request(100), bound).expect_err("a wide window");
    assert_eq!(
        (error.code(), error.operation(), error.is_fatal()),
        ("query_runs_window_too_wide", "query_ledger_runs", false)
    );

    // A prefix of many runs before the window, a narrow window: the key rows past the bound, the
    // window's rows not.
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, T);
    let x = records.instance();
    for _ in 0..6 {
        scheduled_run(&records, x, POLICY_TASK, MAIN);
    }
    records.set_time(SINCE);
    scheduled_run(&records, x, POLICY_TASK, MAIN);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    assert_eq!(key_rows(&database, "dispatch", POLICY_PREFIX), 7);
    let asked = prefixed(Some(POLICY_PREFIX), None);
    // The window holds the run's intent, admission and terminal.
    let page = bounded_page(&database, head, &asked, 3).expect("the window's rows are within it");
    assert_eq!(query_runs::take_route(), Some(Route::Window));
    assert_eq!(page.rows, oracle(&database, head, &asked));
    assert_eq!(page.rows.len(), 1);
    let page = bounded_page(&database, head, &request(100), 3).expect("as before");
    assert_eq!(page.rows.len(), 1);

    // Both past the bound: refused, each count cut at the bound plus one.
    let error = bounded_page(&database, head, &asked, 2).expect_err("both counts past the bound");
    assert_eq!(
        refused(&error),
        (
            "query_runs_window_too_wide",
            "query_ledger_runs",
            Some("rows=3 key_rows=3 limit=2"),
            false
        )
    );
    let error = bounded_page(&database, head, &request(100), 2).expect_err("as before");
    assert_eq!(
        refused(&error),
        (
            "query_runs_window_too_wide",
            "query_ledger_runs",
            Some("rows=3 limit=2"),
            false
        )
    );
}

#[test]
fn s4c_d_walks_past_what_the_window_holds_beyond_the_key_rows_leave_the_key_route() {
    // Three scheduled runs of the policy task before the window on B; on A a run of it dispatched
    // before the window and in its entry phase in it, then eight runs by hand that fail at their
    // entry check. Four key rows, eight rows in the window: the walk on A after the run's entry
    // fact reads the eight terminals, past the four it may.
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, T);
    let a = records.instance();
    let b = records.instance();
    for _ in 0..3 {
        scheduled_run(&records, b, POLICY_TASK, MAIN);
    }
    let spanning = records.run(a);
    records.intent(records.tick(), spanning.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &spanning);
    records.set_time(SINCE);
    records.entry(records.tick(), &spanning);
    for _ in 0..8 {
        failing_run(&records, a);
    }
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    assert_eq!(key_rows(&database, "dispatch", POLICY_PREFIX), 4);

    let asked = prefixed(Some(POLICY_PREFIX), None);
    let whole = oracle(&database, head, &asked);
    assert_eq!(
        whole
            .iter()
            .map(|row| row.status.request_id)
            .collect::<Vec<_>>(),
        vec![spanning.identity.request_id],
        "A's run alone"
    );
    let (rows, routes) = paged(&database, head, &asked, &complete());
    assert_eq!(rows, whole);
    assert_eq!(routes, vec![Route::KeysThenWindow]);
    let page = bounded_page(&database, head, &asked, 8).expect("the window's rows are within it");
    assert_eq!(query_runs::take_route(), Some(Route::KeysThenWindow));
    assert_eq!(page.rows, whole);
    // The window's rows past the bound too: refused, the walk's rows added to the key rows.
    let error = bounded_page(&database, head, &asked, 5).expect_err("both past the bound");
    assert_eq!(
        refused(&error),
        (
            "query_runs_window_too_wide",
            "query_ledger_runs",
            Some("rows=6 key_rows=8 limit=5"),
            false
        )
    );
}

#[test]
fn s4c_e_on_an_index_that_does_not_start_at_1_a_page_with_a_prefix_reads_as_before() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let x = records.instance();
    let y = records.instance();
    scheduled_run(&records, x, POLICY_TASK, MAIN);
    // Its intent below the index's start, its admission (no entry check before it) at it.
    let straddling = records.run(x);
    records.intent(records.tick(), straddling.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &straddling);
    let admitted = records.admitted(records.tick(), &straddling, MAIN);
    records.ended(records.tick(), &straddling, TaskOutcome::Success);
    whole_run(&records, y, MAIN);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET from_sequence={}",
            encode(admitted.sequence())
        ),
    );
    let partial = QueryRunsCoverage {
        state: QueryRunsCoverageState::Partial,
        from_sequence: Some(admitted.sequence()),
    };
    for asked in [
        prefixed(Some(POLICY_PREFIX), None),
        prefixed(None, Some(MAIN_PREFIX)),
    ] {
        let whole = oracle(&database, head, &asked);
        for limit in [100, 1] {
            let asked = QueryRunsRequest {
                limit,
                ..asked.clone()
            };
            let (rows, routes) = paged(&database, head, &asked, &partial);
            assert_eq!(rows, whole, "{asked:?}");
            assert!(
                routes.iter().all(|route| *route == Route::Window),
                "{routes:?}"
            );
        }
    }
    let (rows, _) = paged(
        &database,
        head,
        &prefixed(Some(POLICY_PREFIX), None),
        &partial,
    );
    assert_eq!(
        rows.iter()
            .map(|row| (row.status.request_id, row.catalog_task_id.as_deref()))
            .collect::<Vec<_>>(),
        vec![(straddling.identity.request_id, Some(POLICY_TASK))]
    );
}

#[test]
fn s4c_f_every_statement_the_key_route_adds_passes_the_plan_rule_through_its_index() {
    for sql in KEYED_STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        assert!(
            check
                .plan
                .iter()
                .any(|step| step.trim_start().starts_with("SEARCH ledger_run_facts")),
            "{sql}: {check:?}"
        );
        if let Some((_, named)) = sql.split_once("INDEXED BY ") {
            let index = named.split(' ').next().expect("an index");
            assert!(
                check.plan.iter().any(|step| step.contains(index)),
                "{sql}: {check:?}"
            );
        }
    }
}
