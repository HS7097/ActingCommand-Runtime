// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R9a (since 0.12.206; `contracts/ledger-observer.md` §11.12): what was reclaimed of a
// run's records, in the answers the run is shown by. On a real Runtime host started on a closed formal
// root (`gate_468_s5`'s runs), each answer read as its reader reads it: the Lab's rows `runs`, `run show`
// and `run evidence`, which its command line and its MCP server answer alike, and the console's own
// request `QueryRuns`.
// - On the root as it is, of format 2, no answer names the member.
// - On the same root of format 3 with rows of four of its six runs, in the three states and one that does
//   not read: every answer about a run with a row says it, the one that does not read with its code and
//   the answer whole; every answer about a run without one, and the rest of each answer, is the one of
//   before. `runs` says it by the run index, on the Lab's entry and on the console's, and run by run.
//
// Real formal roots, fixed record times, no sleep. The format is R2's helper's, the rows are written by
// hand: no production code writes one yet.

use super::gate_468_s5::{
    Fixture, R1, R2, R3, R4, R5, R6, SINCE, UNTIL, answered, asked, codes, connect_lab, connect_ui,
    hold_fill, index_of_nothing, rewrite_run_index, seeded_root, start, stored, whole,
};
use super::*;
use actingcommand_contract::{MAX_QUERY_RUNS_ROWS, QueryRunsRequest};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::Connection;
use actingcommand_lab_ops::table::operation_table;
use actingcommand_ledger::{ReclaimForTest, reclaim_for_test};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_database::RuntimeDatabase;
use serde_json::{Value, json};

/// When the rows were written.
const AT: u64 = UNTIL + 50_000;
/// The member.
const MEMBER: &str = "reclaimed";

/// One row of `ledger_reclaimed_runs`: the place of its run in the fixture, its class, its state and its
/// count.
type Row = (usize, &'static str, &'static str, i64);

const ROWS: [Row; 5] = [
    (R1, "observations", "done", 40),
    (R1, "steps", "done", 3),
    (R2, "steps", "marked", 7),
    (R3, "steps", "done", -1),
    (R4, "observations", "partial", 5),
];

/// What the answers about the run at `place` say of it.
fn expected(place: usize) -> Option<Value> {
    let of = |class: &str, state: &str, records: u64| {
        json!({
            "class": class,
            "state": state,
            "records": records,
            "at_unix_ms": AT,
        })
    };
    match place {
        R1 => {
            let steps = of("steps", "done", 3);
            let observations = of("observations", "done", 40);
            Some(json!({"classes": [steps, observations]}))
        }
        R2 => {
            let steps = of("steps", "marked", 7);
            Some(json!({"classes": [steps]}))
        }
        R3 => Some(json!({
            "classes": [],
            "unread_code": "ledger_reclaimed_run_unreadable",
        })),
        R4 => {
            let observations = of("observations", "partial", 5);
            Some(json!({"classes": [observations]}))
        }
        _ => None,
    }
}

/// Makes the closed root one of format 3 with [`ROWS`], `runs` the run ids by their place.
fn write_rows(root: &TempDir, runs: &[String]) {
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the root's database");
    reclaim_for_test(&database, &[], ReclaimForTest::Reclaimed).expect("the tables");
    drop(database);
    let statements = ROWS
        .iter()
        .map(|(place, class, state, records)| {
            format!(
                "INSERT INTO ledger_reclaimed_runs (run_id,class,state,records,at_unix_ms) VALUES ('{}','{class}','{state}',{records},{})",
                runs[*place],
                stored(AT)
            )
        })
        .collect::<Vec<_>>();
    rewrite_run_index(root, &statements);
}

/// The line of the Lab's row `name` about the run `request`, on `client`, as the command line answers it.
fn row_line(client: &RuntimeClient, root: &TempDir, name: &str, request: &Value) -> Value {
    let table = operation_table().unwrap_or_else(|outcome| panic!("the table reads: {outcome}"));
    let operation = table
        .operation(name)
        .unwrap_or_else(|| panic!("the table has the row {name}"));
    let Value::Object(params) = json!({"id": request}) else {
        unreachable!("parameters are an object");
    };
    let place = || Place {
        state_root: Ok(root.path().to_path_buf()),
        root: None,
    };
    let caller = Caller {
        place: &place,
        unlocated: "the state root is not located",
        connection: Connection::Kept(client),
        budget: None,
        cursor: CursorBinding::fresh(),
    };
    let exit = core_ops::answer(operation, &params, &caller);
    let line = exit
        .line
        .unwrap_or_else(|error| panic!("{name}: the line does not encode: {error}"));
    assert_eq!(exit.code, 0, "{name}: {line}");
    line
}

/// Every answer about the runs of the window, by their place: their rows of `runs`, and what `run show`
/// and `run evidence` answer of each; the ledger's head aside, which each start moves.
struct Answers {
    rows: Vec<Value>,
    shown: Vec<Value>,
    evidence: Vec<Value>,
}

impl Answers {
    fn read(client: &RuntimeClient, fixture: &Fixture) -> Self {
        let all = answered(client, &asked(100));
        assert!(all.warnings().is_empty(), "{:?}", all.warnings());
        let of_each = |name: &str| {
            fixture
                .runs
                .iter()
                .map(|run| {
                    let request = json!(run.request);
                    let mut line = row_line(client, &fixture.root, name, &request);
                    if let Some(head) = line.pointer_mut("/evidence/snapshot_ledger_position") {
                        *head = json!(0);
                    }
                    line
                })
                .collect::<Vec<_>>()
        };
        Self {
            rows: rows_of(&whole(&all)),
            shown: of_each("run show"),
            evidence: of_each("run evidence"),
        }
    }
}

fn rows_of(answer: &Value) -> Vec<Value> {
    let rows = answer["runs"].as_array().expect("the rows").clone();
    assert_eq!(rows.len(), 6, "every run of the window: {answer}");
    rows
}

/// Each of `after`, the answers about the runs by their place, says what is [`expected`] of its run and
/// is otherwise the answer of `before`.
fn assert_said(case: &str, before: &[Value], after: &[Value]) {
    assert_eq!(before.len(), after.len(), "{case}");
    for (place, (before, after)) in before.iter().zip(after).enumerate() {
        let mut rest = after.clone();
        let said = rest
            .as_object_mut()
            .expect("an answer is an object")
            .remove(MEMBER);
        assert_eq!(said, expected(place), "{case}, run {place}: {after}");
        assert_eq!(&rest, before, "{case}, run {place}: the rest");
    }
}

/// The rows of a page the console asks for itself, the ledger's head aside.
fn console_rows(console: &RuntimeClient, with_reclaimed: bool) -> Vec<Value> {
    let page = console
        .query_runs(QueryRunsRequest {
            instance_id: None,
            since_unix_ms: SINCE,
            until_unix_ms: Some(UNTIL),
            cursor: None,
            limit: MAX_QUERY_RUNS_ROWS,
            states: Vec::new(),
            dispatch: None,
            task_prefix: None,
            package_prefix: None,
            with_reclaimed,
        })
        .expect("the console's page");
    page.rows
        .iter()
        .map(|row| {
            let mut row = serde_json::to_value(row).expect("a row's JSON");
            *row.pointer_mut("/status/evidence/snapshot_ledger_position")
                .expect("the row's snapshot") = json!(0);
            row
        })
        .collect()
}

#[test]
fn r9a_every_answer_about_a_run_says_what_was_reclaimed_of_it_and_no_other_does() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let before = Answers::read(&client, &fixture);
    for answer in before
        .rows
        .iter()
        .chain(&before.shown)
        .chain(&before.evidence)
    {
        assert!(answer.get(MEMBER).is_none(), "format 2: {answer}");
    }
    let runs = before
        .rows
        .iter()
        .map(|row| row["run_id"].as_str().expect("a run id").to_owned())
        .collect::<Vec<_>>();
    let asked_runs = before
        .rows
        .iter()
        .map(|row| serde_json::from_value(row["run_id"].clone()).expect("a run id"))
        .collect::<Vec<RunId>>();
    let nothing = client
        .reclaimed_runs(&asked_runs)
        .expect("a ledger with every record");
    assert!(nothing.runs.is_empty(), "{nothing:?}");
    drop(client);
    host.close().expect("close the Runtime host");

    write_rows(&fixture.root, &runs);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let after = Answers::read(&client, &fixture);
    assert_said("runs", &before.rows, &after.rows);
    assert_said("run show", &before.shown, &after.shown);
    assert_said("run evidence", &before.evidence, &after.evidence);
    for place in [R5, R6] {
        assert!(
            after.rows[place].get(MEMBER).is_none(),
            "a run without a row"
        );
    }

    // The console's entry: the Lab's row there, and its own request, which says it only where asked.
    let console = connect_ui(&fixture.root);
    let on_ui = answered(&console, &asked(100));
    assert_said("runs on ui", &before.rows, &rows_of(&whole(&on_ui)));
    let unasked = console_rows(&console, false);
    assert!(
        unasked.iter().all(|row| row.get(MEMBER).is_none()),
        "{unasked:?}"
    );
    assert_said("QueryRuns", &unasked, &console_rows(&console, true));
    drop(console);
    drop(client);
    host.close().expect("close the Runtime host");

    // Read run by run, the index covering nothing.
    index_of_nothing(&fixture.root);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let old_way = answered(&client, &asked(100));
    assert_eq!(codes(&old_way.warnings()), ["run_index_not_covering"]);
    assert_said("run by run", &before.rows, &rows_of(&whole(&old_way)));
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}
