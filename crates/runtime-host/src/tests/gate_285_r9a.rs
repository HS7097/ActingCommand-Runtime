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
// - On a root of two runs of two steps each, whose step and recognition records are then really taken
//   out, all of the one run's and the first recognition of the other's: `run show` and `run evidence`
//   still answer, each says what was taken, and each is the answer of before without exactly that.
//
// Real formal roots, fixed record times, no sleep. The format and the records taken out are R2's
// helper's, the rows are written by hand: no production code does either yet.

use super::gate_468_s5::{
    Fixture, R1, R2, R3, R4, R5, R6, Records, SINCE, UNTIL, answered, asked, codes, connect_lab,
    connect_ui, hold_fill, index_of_nothing, open_records, rewrite_run_index, seeded_root, start,
    stored, whole,
};
use super::*;
use actingcommand_contract::{
    IssuedInstanceId, MAX_QUERY_RUNS_ROWS, QueryRunsRequest, RecognizedTarget,
    RecognizedTargetRole, RequestId,
};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::Connection;
use actingcommand_lab_ops::table::operation_table;
use actingcommand_ledger::{ReclaimForTest, reclaim_for_test};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_database::RuntimeDatabase;
use serde_json::{Value, json};

/// When the rows were written.
pub(super) const AT: u64 = UNTIL + 50_000;
/// The member.
pub(super) const MEMBER: &str = "reclaimed";

/// The page every step of [`stepped`]'s runs starts from and ends on, and the target found there.
pub(super) const PAGE: &str = "neutral/home";
const TARGET: &str = "neutral.button";

/// One row of `ledger_reclaimed_runs`: the place of its run in the fixture, its class, its state and how
/// many of its records are gone.
type Row = (usize, &'static str, &'static str, i64);

const ROWS: [Row; 5] = [
    (R1, "observations", "done", 40),
    (R1, "steps", "done", 3),
    (R2, "steps", "marked", 0),
    (R3, "steps", "done", -1),
    (R4, "observations", "partial", 5),
];

/// What an answer says of one class of its run's records.
pub(super) fn of_class(class: &str, state: &str, records: u64) -> Value {
    json!({
        "class": class,
        "state": state,
        "records": records,
        "at_unix_ms": AT,
    })
}

/// What the answers about the run at `place` say of it.
fn expected(place: usize) -> Option<Value> {
    match place {
        R1 => {
            let steps = of_class("steps", "done", 3);
            let observations = of_class("observations", "done", 40);
            Some(json!({"classes": [steps, observations]}))
        }
        R2 => {
            let steps = of_class("steps", "marked", 0);
            Some(json!({"classes": [steps]}))
        }
        R3 => Some(json!({
            "classes": [],
            "unread_code": "ledger_reclaimed_run_unreadable",
        })),
        R4 => {
            let observations = of_class("observations", "partial", 5);
            Some(json!({"classes": [observations]}))
        }
        _ => None,
    }
}

/// Makes the closed root one of format 3 without the records at `gone`, and with `rows`, each of a run
/// by its id, as in [`ROWS`].
pub(super) fn take_out(root: &TempDir, gone: &[u64], rows: &[(&str, &str, &str, i64)]) {
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the root's database");
    reclaim_for_test(&database, gone, ReclaimForTest::Reclaimed).expect("format 3");
    drop(database);
    let statements = rows
        .iter()
        .map(|(run, class, state, records)| {
            format!(
                "INSERT INTO ledger_reclaimed_runs (run_id,class,state,records,at_unix_ms) VALUES ('{run}','{class}','{state}',{records},{})",
                stored(AT)
            )
        })
        .collect::<Vec<_>>();
    rewrite_run_index(root, &statements);
}

/// One run of [`stepped`]: its request, and the sequences of its step records and of its recognitions.
pub(super) struct SteppedRun {
    pub(super) request: RequestId,
    pub(super) steps: Vec<u64>,
    pub(super) recognitions: Vec<u64>,
}

/// A whole run by hand of two steps, each started after the recognition it decided on.
pub(super) fn stepped(records: &mut Records, instance: IssuedInstanceId) -> SteppedRun {
    let run = records.run(instance);
    records.by_hand(&run);
    records.admitted(&run);
    let mut steps = Vec::new();
    let mut recognitions = Vec::new();
    for step_index in 0..2 {
        let recognized = records.fact(
            &run,
            TaskSemanticFact::RecognitionCompleted {
                candidate_pages: vec![PAGE.to_owned()],
                matched_page: Some(PAGE.to_owned()),
                frame_width: 1_280,
                frame_height: 720,
                targets: vec![RecognizedTarget {
                    target_id: TARGET.to_owned(),
                    role: RecognizedTargetRole::Required,
                    passed: true,
                    region: None,
                }],
                candidate_scores: None,
            },
        );
        recognitions.push(recognized.sequence());
        let operation_label = format!("neutral.step.{step_index}");
        let started = records.fact(
            &run,
            TaskSemanticFact::StepStarted {
                step_index,
                operation_label: operation_label.clone(),
                from_page: PAGE.to_owned(),
                phase: None,
                external: None,
            },
        );
        let finished = records.fact(
            &run,
            TaskSemanticFact::StepFinished {
                step_index,
                operation_label,
                page_label: PAGE.to_owned(),
                phase: None,
            },
        );
        steps.extend([started.sequence(), finished.sequence()]);
    }
    records.ended(&run, TaskOutcome::Success);
    SteppedRun {
        request: run.request,
        steps,
        recognitions,
    }
}

/// The line of the Lab's row `name` about the run `request`, on `client`, as the command line answers it,
/// the ledger's head aside, which each start moves.
pub(super) fn row_line(
    client: &RuntimeClient,
    root: &TempDir,
    name: &str,
    request: &Value,
) -> Value {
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
    let mut line = exit
        .line
        .unwrap_or_else(|error| panic!("{name}: the line does not encode: {error}"));
    assert_eq!(exit.code, 0, "{name}: {line}");
    if let Some(head) = line.pointer_mut("/evidence/snapshot_ledger_position") {
        *head = json!(0);
    }
    line
}

/// Every answer about the runs of the window, by their place: their rows of `runs`, and what `run show`
/// and `run evidence` answer of each.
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
                .map(|run| row_line(client, &fixture.root, name, &json!(run.request)))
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

    take_out(
        &fixture.root,
        &[],
        &ROWS.map(|(place, class, state, records)| (runs[place].as_str(), class, state, records)),
    );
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

#[test]
fn r9a_a_run_whose_records_are_gone_is_shown_without_them_and_says_so() {
    let root = TempDir::new().expect("the state root");
    let (mut records, database) = open_records(&root);
    let instance = records.instance();
    let emptied = stepped(&mut records, instance);
    let thinned = stepped(&mut records, instance);
    records.ledger.close().expect("close the fixture's writer");
    drop(database);
    // What `run show` and `run evidence` answer of the two runs.
    let read = |client: &RuntimeClient| {
        [&emptied, &thinned].map(|run| {
            ["run show", "run evidence"]
                .map(|name| row_line(client, &root, name, &json!(run.request)))
        })
    };

    // Every record is there. This start also takes the planning signals past the fixture's records, so
    // the next one needs none of them.
    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let before = read(&client);
    drop(client);
    host.close().expect("close the Runtime host");
    for [shown, evidence] in &before {
        assert!(shown.get(MEMBER).is_none(), "{shown}");
        assert!(evidence.get(MEMBER).is_none(), "{evidence}");
        assert_eq!(shown["progress"]["step_index"], json!(1), "{shown}");
        let steps = evidence["steps"].as_array().expect("the steps");
        assert_eq!(steps.len(), 2, "{evidence}");
        for step in steps {
            assert_eq!(step["targets"][0]["target"], json!(TARGET), "{evidence}");
        }
    }

    // The one run's step and recognition records are taken out, and the other's first recognition.
    let [emptied_id, thinned_id] = before
        .each_ref()
        .map(|[shown, _]| shown["run_id"].as_str().expect("a run id"));
    let gone = [
        &emptied.steps[..],
        &emptied.recognitions[..],
        &thinned.recognitions[..1],
    ]
    .concat();
    take_out(
        &root,
        &gone,
        &[
            (emptied_id, "steps", "done", 4),
            (emptied_id, "observations", "done", 2),
            (thinned_id, "observations", "partial", 1),
        ],
    );
    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let after = read(&client);

    // `run show` has no progress without step records; the run's end and the rest are as they were.
    let mut expected = before.clone();
    let steps = of_class("steps", "done", 4);
    let observations = of_class("observations", "done", 2);
    let said = json!({"classes": [steps, observations]});
    let [shown, evidence] = &mut expected[0];
    shown
        .as_object_mut()
        .expect("an answer is an object")
        .remove("progress");
    shown[MEMBER] = said.clone();
    evidence["steps"] = json!([]);
    evidence[MEMBER] = said;
    // The step that decided on the first recognition has no target, the other keeps its own.
    let observations = of_class("observations", "partial", 1);
    let said = json!({"classes": [observations]});
    let [shown, evidence] = &mut expected[1];
    shown[MEMBER] = said.clone();
    evidence["steps"][0]["targets"] = json!([]);
    evidence[MEMBER] = said;
    assert_eq!(after, expected);

    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the Runtime host");
}
