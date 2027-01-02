// SPDX-License-Identifier: AGPL-3.0-only

//! Who is paused, in a diagnosis (since 0.12.205; `contracts/runtime-state-observation.md`, "Who is
//! paused"): `suspended` is read of the running Runtime, in a request of its own, and the `actingd
//! suspended` child only adds the detail. What the child did not bring is named and leaves the
//! diagnosis complete; what the Runtime did not answer leaves it incomplete; a diagnosis that fails
//! leaves no child running. On the runtime client's scripted Runtime, a program root with a made-up
//! manifest and a child that is a closure: no process, no device, no clock.

use crate::child::never_ending::{Fate, wait_for_one};
use crate::child::{Captured, ChildFailure};
use crate::cli_line;
use crate::diagnose::{self, Clock, DiagnoseRequest, Failure, StandsStill, SuspensionReport};
use crate::events::CursorBinding;
use crate::front::Connection;
use crate::overview::Warning;
use crate::schedule::{DIAGNOSE_ROWS_KEY, diagnose_rows_fact_key};
use actingcommand_contract::outcome::{CodeStr, Detail, Outcome};
use actingcommand_contract::{
    FactScalar, FactValue, IdentifierIssuer, OriginModule, OwnerEpoch, QueryRunsCoverage,
    QueryRunsCoverageState, QueryRunsPage, RUNTIME_FACT_SCHEMA_VERSION, RuntimeControlPlaneStatus,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeEventQueryPage, RuntimeFactRecord,
    RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus, RuntimeOperation,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult, RuntimeScheduleExplanation,
    SchedulePausedTask, SchedulePausedTasks,
};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitStatus;
use tempfile::TempDir;

/// The diagnosis's window starts here; the report's clock slot was recorded in it.
const SINCE: u64 = 1_700_000_000_000;
/// The ledger position of every scripted page.
const SNAPSHOT: u64 = 9;
const ALIAS: &str = "neutral.a";
const OTHER: &str = "neutral.b";
const FAILURE: RuntimeErrorCode = RuntimeErrorCode::CaptureFailed;
/// The lists of a diagnosis the report alone gives, in the answer's order.
const REPORT_LISTS: [&str; 8] = [
    "packs",
    "remedies",
    "reruns",
    "lift",
    "repeating",
    "report_warnings",
    "clock_slots",
    "held",
];

// ---- The program root, the child and the Runtime ----

/// A program root whose Runtime's manifest is `manifest` (none there without one).
fn program_root(manifest: Option<&str>) -> TempDir {
    let root = TempDir::new().expect("tempdir");
    let runtime = root.path().join("runtime");
    fs::create_dir_all(&runtime).expect("the runtime folder");
    if let Some(manifest) = manifest {
        fs::write(runtime.join("BUILD-MANIFEST.json"), manifest).expect("a manifest");
    }
    root
}

/// A manifest that declares `runtime-client` up to `max`.
fn declaring(max: u64) -> String {
    json!({"interfaces": {
        "schema_version": "actingcommand.component-interfaces.v1",
        "speaks": {"runtime-client": [18, max]}
    }})
    .to_string()
}

/// A child still running at its deadline, ended there.
fn late(_state_root: &Path) -> Result<Captured, ChildFailure> {
    Err(ChildFailure::Ended)
}

/// A child that printed `document` in time.
fn printed(document: &Value) -> Result<Captured, ChildFailure> {
    Ok(Captured {
        status: ExitStatus::default(),
        stdout: document.to_string().into_bytes(),
        stderr: Vec::new(),
    })
}

/// A child that printed [`report`] in time.
fn in_time(state_root: &Path) -> Result<Captured, ChildFailure> {
    printed(&report(state_root))
}

/// A whole report of `actingd suspended` on `state_root`: one pair paused, one a changed package
/// lifts, and a row of every other list.
fn report(state_root: &Path) -> Value {
    json!({
        "schema_version": "actingcommand.actingd.suspended.v2",
        "outcome": {"code": "suspended_reported", "category": "success", "values": {}},
        "state_root": state_root,
        "through_sequence": SNAPSHOT,
        "daemon_started_at_unix_ms": SINCE,
        "suspended": [{
            "task_id": "neutral.paused",
            "instance_id": ALIAS,
            "procedure_ref": "package.neutral.paused",
            "failure": {"code": FAILURE.as_str(), "category": "error", "values": {}},
            "pause_cause": "repeated_failure",
            "paused": {
                "execution_sequence": 7,
                "observed_at_unix_ms": SINCE + 1,
                "decision_id": "decision:paused",
                "run_id": null
            },
            "step": {"scope": "main", "operation_label": "neutral.step"},
            "package": {"paused_hash_prefix": "0000", "current_hash_prefix": "0000", "layers": []},
            "lifts_when": "content_hash_changes"
        }],
        "lifted": [{
            "task_id": "neutral.changed",
            "instance_id": OTHER,
            "lifted_by": "main_hash",
            "effective": "next_evaluation",
            "paused": {"observed_at_unix_ms": SINCE + 2, "decision_id": "decision:changed"}
        }],
        "repeating": [{"task_id": "neutral.repeating", "instance_id": ALIAS}],
        "warnings": ["config_newer_than_daemon_start"],
        "clock_slots": [{
            "code": "clock_slot_refused",
            "task_id": "neutral.slot",
            "instance_id": ALIAS,
            "recorded_at_unix_ms": SINCE + 3
        }],
        "packs": [{"package_id": "neutral.pack", "instances": [ALIAS]}],
        "remedies": [{"task_id": "neutral.remedy", "instance_id": ALIAS}],
        "reruns": [{"task_id": "neutral.rerun", "instance_id": ALIAS}],
        "held": [{
            "task_id": "neutral.held",
            "instance_id": ALIAS,
            "held_since_unix_ms": SINCE
        }]
    })
}

/// The pause of `task_id` on `alias` by the dispatch `decision_id`, as the Runtime lists it.
fn pause(alias: &str, task_id: &str, decision_id: &str) -> SchedulePausedTask {
    SchedulePausedTask {
        instance_alias: alias.to_owned(),
        task_id: task_id.to_owned(),
        in_catalog: true,
        decision_id: decision_id.to_owned(),
        pause_cause: Some("repeated_failure".to_owned()),
        failure_code: Some(CodeStr::from(FAILURE.code())),
        since_unix_ms: Some(SINCE + 1),
    }
}

/// The two pauses of [`report`], which the Runtime holds both: it measures no package.
fn both_pauses() -> Vec<SchedulePausedTask> {
    vec![
        pause(ALIAS, "neutral.paused", "decision:paused"),
        pause(OTHER, "neutral.changed", "decision:changed"),
    ]
}

/// The explanation's answer with `paused_tasks`, and no entry.
fn explained(
    request: &RuntimeRequest,
    paused_tasks: Option<SchedulePausedTasks>,
) -> ScriptedAnswer {
    ScriptedAnswer::completed(
        request,
        RuntimeResult::ScheduleExplanation {
            explanation: Box::new(RuntimeScheduleExplanation {
                evaluated_at_unix_ms: None,
                catalog_hash: None,
                instances: Vec::new(),
                paused_tasks,
            }),
        },
    )
}

/// The Runtime holds the pauses `tasks`, `tasks_total` in all.
fn holding(
    tasks: Vec<SchedulePausedTask>,
    tasks_total: u32,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| explained(request, Some(SchedulePausedTasks { tasks, tasks_total }))
}

/// A refusal of the Runtime, which goes on answering: denied, `lease_busy`.
fn denied(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false).receipt_outcome(None, None),
    )
}

/// An event page without a row.
fn no_events(request: &RuntimeRequest) -> ScriptedAnswer {
    let RuntimeOperation::QueryEvents { page, .. } = request.operation() else {
        panic!("an event page is read, got {:?}", request.operation());
    };
    let page = RuntimeEventQueryPage::new(Vec::new(), SNAPSHOT, page.limit(), false, None)
        .expect("an empty page");
    ScriptedAnswer::completed(request, RuntimeResult::EventPage { page })
}

/// The bound of `not_run`, the one fact a diagnosis reads.
fn not_run_bound(request: &RuntimeRequest) -> ScriptedAnswer {
    let row = BTreeMap::from([
        (
            "key".to_owned(),
            FactScalar::String(DIAGNOSE_ROWS_KEY.to_owned()),
        ),
        ("value".to_owned(), FactScalar::Integer(10)),
    ]);
    ScriptedAnswer::completed(
        request,
        RuntimeResult::RuntimeFactSnapshot {
            snapshot: RuntimeFactSnapshot {
                schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
                ledger_position: SNAPSHOT,
                taken_at_unix_ms: SINCE,
                snapshot_id: SNAPSHOT,
                part: 1,
                parts: 1,
                records: vec![RuntimeFactRecord {
                    scope: RuntimeFactScope::Runtime,
                    key: diagnose_rows_fact_key(),
                    value: FactValue::RecordList(vec![row]),
                    observed_at_unix_ms: SINCE,
                    source: OriginModule::Runtime,
                    ttl_ms: None,
                }],
            },
            config_version: None,
            records_total: None,
        },
    )
}

/// The run index covers the window, which holds no run.
fn no_runs(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::completed(
        request,
        RuntimeResult::RunsQueried {
            page: Box::new(QueryRunsPage {
                rows: Vec::new(),
                snapshot_ledger_position: SNAPSHOT,
                next: None,
                coverage: QueryRunsCoverage {
                    state: QueryRunsCoverageState::Complete,
                    from_sequence: Some(1),
                },
            }),
        },
    )
}

/// The reads of a diagnosis before it asks for the pauses, each answered whole and without a row: the
/// errors page and the three types of `failures_grouped`.
fn up_to_the_pauses() -> ScriptedConnection {
    (0..4).fold(ScriptedConnection::new(), |connection, _| {
        connection.request(no_events)
    })
}

/// `connection`, then the reads of a diagnosis after the pauses, each answered whole and without a
/// row: the candidates and the bound of `not_run`, and the window's runs. `candidates` answers the
/// explanation that asks for the candidate rows.
fn then_the_rest(
    connection: ScriptedConnection,
    candidates: fn(&RuntimeRequest) -> ScriptedAnswer,
) -> ScriptedConnection {
    connection
        .request(candidates)
        .request(not_run_bound)
        .request(no_runs)
}

/// The candidates' explanation, without one.
fn no_candidates(request: &RuntimeRequest) -> ScriptedAnswer {
    explained(request, None)
}

/// A Runtime that holds the pauses `tasks` and answers every other read.
fn whole_runtime(tasks: Vec<SchedulePausedTask>) -> ScriptedConnection {
    let total = u32::try_from(tasks.len()).expect("a small list");
    then_the_rest(
        up_to_the_pauses().request(holding(tasks, total)),
        no_candidates,
    )
}

/// What one diagnosis of every instance answered.
struct Diagnosed {
    /// The answer as the command line prints it, without its `warnings`.
    answer: Value,
    /// The codes of its warnings.
    warnings: Vec<String>,
    /// Every explanation request the Runtime received.
    explanations: Vec<Value>,
}

/// A diagnosis of every instance from the program root `root` on a Runtime scripted as `script`,
/// whose child does what `child` gives for the state root.
fn diagnosed(
    root: &TempDir,
    child: impl FnOnce(&Path) -> Result<Captured, ChildFailure>,
    script: ScriptedConnection,
) -> Diagnosed {
    diagnosed_over(root, child, vec![script])
}

/// [`diagnosed`] on a Runtime of the connections `script`, one after the other.
fn diagnosed_over(
    root: &TempDir,
    child: impl FnOnce(&Path) -> Result<Captured, ChildFailure>,
    script: Vec<ScriptedConnection>,
) -> Diagnosed {
    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |_| script);
    let ended = child(state.path());
    let clock = StandsStill::here();
    let (diagnosis, query) = diagnose::read_over(
        Connection::per_call(),
        state.path(),
        &every_instance(),
        SINCE,
        SuspensionReport::waited_for(root.path().to_path_buf(), move |_| ended),
        clock.unreached(),
        &clock,
    )
    .unwrap_or_else(|failure| panic!("the diagnosis: {}", failure.outcome()));
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the call's"
    );
    let explanations = record
        .connections
        .iter()
        .flat_map(|connection| &connection.requests)
        .map(|request| request.operation())
        .filter(|operation| matches!(operation, RuntimeOperation::ScheduleExplanation { .. }))
        .map(|operation| serde_json::to_value(operation).expect("the request encodes"))
        .collect();
    let answer = diagnosis
        .within_budget(
            None,
            &|kept: usize| diagnosis.errors_page(&query, CursorBinding::fresh(), kept),
            &|outcome: &Outcome| cli_line::outcome_value(outcome, Detail::Full),
        )
        .unwrap_or_else(|failure| panic!("the answer: {}", failure.outcome()));
    let warnings = diagnosis
        .warnings
        .iter()
        .map(|warning| match warning {
            Warning::Outcome(outcome) => outcome.code().as_str().to_owned(),
            Warning::Runtime(error) => error.outcome().code().as_str().to_owned(),
        })
        .collect();
    Diagnosed {
        answer,
        warnings,
        explanations,
    }
}

fn every_instance() -> DiagnoseRequest {
    DiagnoseRequest {
        instance: None,
        task_id: None,
        since_unix_ms: Some(SINCE),
    }
}

/// The explanation request for the tasks a pause holds, and the one for the candidate rows.
fn asked_for_pauses() -> Value {
    json!({"operation": "schedule_explanation", "candidates": false, "with_paused_tasks": true})
}

fn asked_for_candidates() -> Value {
    json!({"operation": "schedule_explanation", "candidates": true})
}

/// The members of `answer` that say something is not whole.
fn marks(answer: &Value) -> Vec<&str> {
    answer
        .as_object()
        .expect("an answer is an object")
        .keys()
        .map(String::as_str)
        .filter(|name| {
            name.ends_with("incomplete") || name.ends_with("_missing") || *name == "suspended_total"
        })
        .collect()
}

/// The tasks of the rows of `answer`'s `suspended`, in their order.
fn paused_ids(answer: &Value) -> Vec<&str> {
    answer["suspended"]
        .as_array()
        .expect("the rows")
        .iter()
        .map(|row| row["task_id"].as_str().expect("a row names its task"))
        .collect()
}

// ---- The gates ----

// t1. The child still runs at its deadline and is ended there: `suspended` has a row of each pause
// the Runtime holds, its members where the report's row has them and nothing made up where the
// Runtime leaves one out; every list the report alone gives is named and empty; the report's status
// says why. The diagnosis is not incomplete and warns of nothing. The pauses were asked in a request
// of their own, which asks for no candidate row, before the one for the candidates.
#[test]
fn diagnose_core_t1_a_late_child_leaves_the_runtimes_rows_and_names_the_lists_it_left_out() {
    let root = program_root(Some(&declaring(45)));
    let mut gone = pause(OTHER, "neutral.gone", "decision:gone");
    gone.in_catalog = false;
    gone.pause_cause = None;
    gone.failure_code = None;
    gone.since_unix_ms = None;
    let diagnosed = diagnosed(
        &root,
        late,
        whole_runtime(vec![
            pause(ALIAS, "neutral.paused", "decision:paused"),
            gone,
        ]),
    );

    let answer = &diagnosed.answer;
    assert_eq!(
        answer["suspended"],
        json!([
            {
                "task_id": "neutral.paused",
                "instance_id": ALIAS,
                "failure": {"code": FAILURE.as_str()},
                "pause_cause": "repeated_failure",
                "paused": {"observed_at_unix_ms": SINCE + 1, "decision_id": "decision:paused"},
                "in_catalog": true
            },
            {
                "task_id": "neutral.gone",
                "instance_id": OTHER,
                "paused": {"decision_id": "decision:gone"},
                "in_catalog": false
            }
        ]),
        "{answer:#}"
    );
    assert_eq!(answer["suspended_detail_incomplete"], json!(true));
    assert_eq!(answer["suspended_detail_missing"], json!(REPORT_LISTS));
    for list in REPORT_LISTS {
        assert_eq!(answer[list], json!([]), "{list}: {answer:#}");
    }
    assert_eq!(answer["suspended_report"]["status"], json!("unavailable"));
    assert_eq!(
        answer["suspended_report"]["outcome"]["code"],
        json!("suspended_report_timeout"),
        "{answer:#}"
    );
    let mut marks = marks(answer);
    marks.sort_unstable();
    assert_eq!(
        marks,
        ["suspended_detail_incomplete", "suspended_detail_missing"],
        "the diagnosis itself is complete: {answer:#}"
    );
    assert!(diagnosed.warnings.is_empty(), "{:?}", diagnosed.warnings);
    assert_eq!(
        diagnosed.explanations,
        [asked_for_pauses(), asked_for_candidates()]
    );
}

// t2. The child brings its whole report in time: the answer is the one of before, member for member,
// whatever else the Runtime holds. The pair the report lists as paused is its row, with its detail
// and only once; the one a changed package lifts stays under `lift` alone, though the Runtime, which
// measures no package, still holds it. So do the three the Runtime may hold beside them: a pause a
// changed package lifted whose rerun ended by a condition (the report lists it nowhere, the Runtime
// holds it until a run of the pair succeeds or fails), and an earlier pause of each pair the report
// lists.
#[test]
fn diagnose_core_t2_a_child_in_time_answers_what_it_answered_before() {
    let root = program_root(Some(&declaring(45)));
    let state_root = Path::new("neutral");
    let before = report(state_root);
    let whole = json!({
        "window": {"since_unix_ms": SINCE},
        "runs": [],
        "errors_page": {"events": [], "more": false, "snapshot_ledger_position": SNAPSHOT},
        "suspended": before["suspended"],
        "packs": before["packs"],
        "remedies": before["remedies"],
        "reruns": before["reruns"],
        "lift": before["lifted"],
        "repeating": before["repeating"],
        "report_warnings": before["warnings"],
        "clock_slots": before["clock_slots"],
        "held": before["held"],
        "not_run": [],
        "suspended_report": {"status": "ok", "through_sequence": SNAPSHOT},
        "runs_grouped": [],
        "failures_grouped": []
    });
    let held_on_to = vec![
        pause(ALIAS, "neutral.let_go", "decision:let_go"),
        pause(ALIAS, "neutral.paused", "decision:paused-earlier"),
        pause(OTHER, "neutral.changed", "decision:changed-earlier"),
    ];
    for (case, pauses) in [("the same", both_pauses()), ("held on to", held_on_to)] {
        let diagnosed = diagnosed(&root, in_time, whole_runtime(pauses));
        assert_eq!(diagnosed.answer, whole, "{case}: {:#}", diagnosed.answer);
        assert!(
            diagnosed.warnings.is_empty(),
            "{case}: {:?}",
            diagnosed.warnings
        );
    }
}

// t3. What the Runtime did not answer decides `incomplete`. Its refusal of the pauses names
// `suspended` and warns with the refusal, whether the child came or not; the rows are then the
// report's. A call whose deadline came first names `suspended` the same way. Its refusal of the
// candidate rows, asked apart, leaves the pauses there: only `not_run` is gone.
#[test]
fn diagnose_core_t3_what_the_runtime_did_not_answer_is_what_is_incomplete() {
    let root = program_root(Some(&declaring(45)));
    let refused = || then_the_rest(up_to_the_pauses().request(denied), no_candidates);
    let without = diagnosed(&root, late, refused());
    let answer = &without.answer;
    assert_eq!(answer["suspended"], json!([]), "{answer:#}");
    assert_eq!(answer["suspended_incomplete"], json!(true), "{answer:#}");
    assert_eq!(answer["incomplete"], json!(true), "{answer:#}");
    assert_eq!(answer["not_run"], json!([]), "{answer:#}");
    assert_eq!(without.warnings, ["lease_busy"]);

    let beside = diagnosed(&root, in_time, refused());
    let answer = &beside.answer;
    assert_eq!(
        answer["suspended"],
        report(Path::new("neutral"))["suspended"],
        "{answer:#}"
    );
    let mut marked = marks(answer);
    marked.sort_unstable();
    assert_eq!(marked, ["incomplete", "suspended_incomplete"]);
    assert_eq!(beside.warnings, ["lease_busy"]);

    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |_| vec![ScriptedConnection::new()]);
    let clock = StandsStill::here();
    let (spent, _) = diagnose::read_over(
        Connection::per_call(),
        state.path(),
        &every_instance(),
        SINCE,
        SuspensionReport::waited_for(root.path().to_path_buf(), |_| Err(ChildFailure::Ended)),
        clock.now(),
        &clock,
    )
    .unwrap_or_else(|failure| panic!("the diagnosis: {}", failure.outcome()));
    drop(runtime.finish());
    assert!(
        spent
            .incomplete_sections
            .contains(&diagnose::Section::Suspended),
        "{:?}",
        spent.incomplete_sections
    );
    assert!(
        spent.warnings.iter().any(|warning| matches!(
            warning,
            Warning::Outcome(outcome)
                if outcome.code().as_str() == "call_budget_exhausted"
                    && outcome.value("member") == Some(&json!("suspended"))
        )),
        "the cut names suspended"
    );

    let kept = diagnosed(
        &root,
        late,
        then_the_rest(
            up_to_the_pauses().request(holding(both_pauses(), 2)),
            denied,
        ),
    );
    let answer = &kept.answer;
    assert_eq!(
        answer["suspended"].as_array().map(Vec::len),
        Some(2),
        "{answer:#}"
    );
    assert!(answer.get("not_run").is_none(), "{answer:#}");
    assert!(answer.get("suspended_incomplete").is_none(), "{answer:#}");
    assert_eq!(answer["incomplete"], json!(true), "{answer:#}");
    assert_eq!(kept.warnings, ["lease_busy"]);
}

// t4. A diagnosis that fails before it reads the report ends the child and reaps it before it
// answers: where no Runtime is reached, and where no instance has the name asked for. The failure is
// its own, as before. A child that could not be ended is said beside it.
#[test]
fn diagnose_core_t4_a_diagnosis_that_fails_leaves_no_child_running() {
    let root = program_root(Some(&declaring(45)));
    let clock = StandsStill::here();
    let failed = |state: &Path, request: &DiagnoseRequest, report: SuspensionReport| {
        match diagnose::read_over(
            Connection::per_call(),
            state,
            request,
            SINCE,
            report,
            clock.unreached(),
            &clock,
        ) {
            Ok(_) => panic!("a diagnosis that must fail"),
            Err(failure) => failure,
        }
    };
    let never_ending = |fate: &Fate| {
        let fate = fate.clone();
        SuspensionReport::waited_for(root.path().to_path_buf(), move |end_now| {
            wait_for_one(&fate, end_now)
        })
    };

    let no_runtime = TempDir::new().expect("tempdir");
    let fate = Fate::default();
    let failure = failed(no_runtime.path(), &every_instance(), never_ending(&fate));
    assert!(
        fate.ended_and_reaped(),
        "no Runtime: the child is left running"
    );
    assert!(
        matches!(failure, Failure::Runtime(_)),
        "{}",
        failure.outcome()
    );

    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |owner_epoch| {
        vec![ScriptedConnection::new().request(move |request| {
            let status = status_of(owner_epoch);
            ScriptedAnswer::completed(request, RuntimeResult::Status { status })
        })]
    });
    let unknown = DiagnoseRequest {
        instance: Some("neutral.unknown".to_owned()),
        ..every_instance()
    };
    let fate = Fate::default();
    let failure = failed(state.path(), &unknown, never_ending(&fate));
    drop(runtime.finish());
    assert!(
        fate.ended_and_reaped(),
        "an unknown instance: the child is left running"
    );
    assert!(
        matches!(failure, Failure::Selector { .. }),
        "{}",
        failure.outcome()
    );

    let kept = SuspensionReport::waited_for(root.path().to_path_buf(), |_| {
        Err(ChildFailure::Io(io::Error::from(
            io::ErrorKind::PermissionDenied,
        )))
    });
    let outcome = failed(no_runtime.path(), &every_instance(), kept).outcome();
    assert_eq!(outcome.code().as_str(), "runtime_info_unavailable");
    let links = outcome
        .causes()
        .iter()
        .map(|link| (link.relation().as_str(), link.outcome().code().as_str()))
        .collect::<Vec<_>>();
    assert!(
        links.contains(&("related", "suspended_report_io_failed")),
        "{links:?}"
    );
}

/// The Runtime's status, listing [`ALIAS`] alone.
fn status_of(owner_epoch: OwnerEpoch) -> RuntimeControlPlaneStatus {
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("an instance id")
        .transport();
    let instance = RuntimeInstanceStatus::new(ALIAS, instance_id, false, 0, false, false, false)
        .expect("an instance's status");
    RuntimeControlPlaneStatus::new(owner_epoch, vec![instance]).expect("the scripted status")
}

// t5. A Runtime that does not answer the pauses is not asked for them: one whose manifest declares
// `runtime-client` 44, and one whose manifest is missing or is no JSON. With the child's whole
// report the answer is the report's, as before, and nothing is warned of. Without one, or with one
// its deadline cut, who is paused is not known: `suspended` is incomplete, and so is the diagnosis,
// and the warning says why the Runtime was not asked.
#[test]
fn diagnose_core_t5_an_older_runtime_is_not_asked_and_the_child_decides_as_before() {
    let unasked = || then_the_rest(up_to_the_pauses(), no_candidates);
    let cut = |state_root: &Path| {
        let mut document = report(state_root);
        document["warnings"] = json!(["ledger_read_incomplete"]);
        printed(&document)
    };
    let declared = declaring(44);
    for (case, manifest, why) in [
        (
            "44",
            Some(declared.as_str()),
            "runtime_operation_unsupported",
        ),
        ("no manifest", None, "runtime_operation_unsupported"),
        ("no JSON", Some("{"), "install_build_manifest_unreadable"),
    ] {
        let root = program_root(manifest);
        let whole = diagnosed(&root, in_time, unasked());
        assert_eq!(whole.explanations, [asked_for_candidates()], "{case}");
        let answer = &whole.answer;
        assert_eq!(
            answer["suspended"],
            report(Path::new("neutral"))["suspended"],
            "{case}: {answer:#}"
        );
        assert!(marks(answer).is_empty(), "{case}: {answer:#}");
        assert!(whole.warnings.is_empty(), "{case}: {:?}", whole.warnings);

        for (child, without) in [
            ("late", diagnosed(&root, late, unasked())),
            ("cut", diagnosed(&root, cut, unasked())),
        ] {
            let answer = &without.answer;
            assert_eq!(
                answer["suspended_incomplete"],
                json!(true),
                "{case}, {child}: {answer:#}"
            );
            assert_eq!(
                answer["incomplete"],
                json!(true),
                "{case}, {child}: {answer:#}"
            );
            assert_eq!(without.warnings, [why], "{case}, {child}");
        }
    }
}

// t6. A report that came without all of it names what is missing and leaves the diagnosis complete.
// One whose ledger read stopped before its records were read names every list but its warnings, and
// the rows are the Runtime's; one whose read only left parts of rows out names none, and one that
// holds no list under another member names that one alone: both read their lists of pauses, so the
// rows are the report's and the pause a changed package lifts is no row. The Runtime's own list cut
// at its bound is another matter: `suspended` is then incomplete with the Runtime's total, unless the
// report's rows are the answer.
#[test]
fn diagnose_core_t6_a_report_in_part_names_its_lists_and_a_list_past_the_bound_its_total() {
    let root = program_root(Some(&declaring(45)));
    let in_part = |change: fn(&mut Value)| {
        move |state_root: &Path| {
            let mut document = report(state_root);
            change(&mut document);
            printed(&document)
        }
    };
    let unread = in_part(|document| {
        document["warnings"] = json!(["daemon_start_unknown", "ledger_read_incomplete"]);
        document["through_sequence"] = Value::Null;
        for list in [
            "suspended",
            "lifted",
            "repeating",
            "clock_slots",
            "packs",
            "remedies",
            "reruns",
            "held",
        ] {
            document[list] = json!([]);
        }
    });
    let rows_in_part = in_part(|document| {
        document["warnings"] = json!(["ledger_read_incomplete"]);
        document["suspended"][0]["step"] = Value::Null;
    });
    let one_list_gone = in_part(|document| document["held"] = Value::Null);
    let all_but_warnings = REPORT_LISTS
        .into_iter()
        .filter(|list| *list != "report_warnings")
        .collect::<Vec<_>>();
    for (case, diagnosed, missing, paused) in [
        (
            "unread",
            diagnosed(&root, unread, whole_runtime(both_pauses())),
            json!(all_but_warnings),
            json!(["neutral.paused", "neutral.changed"]),
        ),
        (
            "rows in part",
            diagnosed(&root, rows_in_part, whole_runtime(both_pauses())),
            json!([]),
            json!(["neutral.paused"]),
        ),
        (
            "one list gone",
            diagnosed(&root, one_list_gone, whole_runtime(both_pauses())),
            json!(["held"]),
            json!(["neutral.paused"]),
        ),
    ] {
        let answer = &diagnosed.answer;
        assert_eq!(
            answer["suspended_detail_missing"], missing,
            "{case}: {answer:#}"
        );
        assert_eq!(json!(paused_ids(answer)), paused, "{case}: {answer:#}");
        assert_eq!(
            answer["suspended_detail_incomplete"],
            json!(true),
            "{case}: {answer:#}"
        );
        assert!(answer.get("incomplete").is_none(), "{case}: {answer:#}");
        assert!(
            diagnosed.warnings.is_empty(),
            "{case}: {:?}",
            diagnosed.warnings
        );
    }

    let past_the_bound = || {
        let tasks = (0..256)
            .map(|index| {
                pause(
                    ALIAS,
                    &format!("neutral.task_{index:03}"),
                    &format!("decision:{index}"),
                )
            })
            .collect();
        then_the_rest(
            up_to_the_pauses().request(holding(tasks, 257)),
            no_candidates,
        )
    };
    let bounded = diagnosed(&root, late, past_the_bound());
    let answer = &bounded.answer;
    assert_eq!(answer["suspended"].as_array().map(Vec::len), Some(256));
    assert_eq!(answer["suspended_total"], json!(257));
    assert_eq!(answer["suspended_incomplete"], json!(true));
    assert_eq!(answer["incomplete"], json!(true));
    let listed = diagnosed(&root, in_time, past_the_bound());
    assert!(marks(&listed.answer).is_empty(), "{:?}", listed.warnings);
}

// t7. What `null` and `[]` say in a report whose ledger read ran out of its deadline after it began.
// A list it did not finish is `null`, or absent, and is named; one that is there and empty was read
// and is not. Each list is the one and the other in turn. Who is paused follows the two lists a pause
// is in: the report's row where both were read, the Runtime's rows (they have `in_catalog`) where
// `lifted` was not. A report that left out `suspended` alone names no list, and the rows are the
// Runtime's less the pause it has under `lift`. One that read both and found none says that nothing is
// paused, whatever the Runtime holds on to.
#[test]
fn diagnose_core_t7_a_list_the_report_did_not_finish_is_named_and_an_empty_one_is_not() {
    /// Each list by its name in the answer and the report's member, in the answer's order.
    const LISTS: [(&str, &str); 7] = [
        ("packs", "packs"),
        ("remedies", "remedies"),
        ("reruns", "reruns"),
        ("lift", "lifted"),
        ("repeating", "repeating"),
        ("clock_slots", "clock_slots"),
        ("held", "held"),
    ];
    let root = program_root(Some(&declaring(45)));
    for (case, absent) in [("null", false), ("absent", true)] {
        for unfinished in [0, 1] {
            let in_part = |state_root: &Path| {
                let mut document = report(state_root);
                document["warnings"] = json!(["ledger_read_incomplete"]);
                for (index, (_, member)) in LISTS.iter().enumerate() {
                    if index % 2 != unfinished {
                        document[*member] = json!([]);
                    } else if absent {
                        document
                            .as_object_mut()
                            .expect("a report is an object")
                            .remove(*member);
                    } else {
                        document[*member] = Value::Null;
                    }
                }
                printed(&document)
            };
            let diagnosed = diagnosed(&root, in_part, whole_runtime(both_pauses()));
            let answer = &diagnosed.answer;
            let named = LISTS
                .iter()
                .enumerate()
                .filter(|(index, _)| index % 2 == unfinished)
                .map(|(_, (name, _))| *name)
                .collect::<Vec<_>>();
            assert_eq!(
                answer["suspended_detail_missing"],
                json!(named),
                "{case}: {answer:#}"
            );
            assert!(answer.get("incomplete").is_none(), "{case}: {answer:#}");
            let lifted_read = !named.contains(&"lift");
            let paused: &[&str] = if lifted_read {
                &["neutral.paused"]
            } else {
                &["neutral.paused", "neutral.changed"]
            };
            assert_eq!(paused_ids(answer), paused, "{case}: {answer:#}");
            assert_eq!(
                answer["suspended"][0].get("in_catalog").is_none(),
                lifted_read,
                "{case}: {answer:#}"
            );
        }
    }

    let own_rows_unread = diagnosed(
        &root,
        |state_root: &Path| {
            let mut document = report(state_root);
            document["suspended"] = Value::Null;
            printed(&document)
        },
        whole_runtime(both_pauses()),
    );
    let answer = &own_rows_unread.answer;
    assert_eq!(paused_ids(answer), ["neutral.paused"], "{answer:#}");
    assert_eq!(answer["suspended"][0]["in_catalog"], json!(true));
    assert_eq!(answer["suspended_detail_incomplete"], json!(true));
    assert_eq!(answer["suspended_detail_missing"], json!([]), "{answer:#}");

    let none_paused = diagnosed(
        &root,
        |state_root: &Path| {
            let mut document = report(state_root);
            document["suspended"] = json!([]);
            document["lifted"] = json!([]);
            printed(&document)
        },
        whole_runtime(both_pauses()),
    );
    let answer = &none_paused.answer;
    assert_eq!(answer["suspended"], json!([]), "{answer:#}");
    assert!(marks(answer).is_empty(), "{answer:#}");
}

// t8. A Runtime older than its manifest: it declares `runtime-client` 45, cannot decode the request
// for the pauses and ends the connection at it. The client connects anew, and every later read goes
// over the new connection, the pauses asked once. They count as not asked: with the child's whole
// report nothing is incomplete and nothing is warned of, and without one `suspended` alone is
// incomplete, with `runtime_operation_unsupported` as the warning. Where the new connection reaches
// another Runtime every later read fails, and the errors page and `failures_grouped`, read before the
// pauses were asked, are in hand.
#[test]
fn diagnose_core_t8_a_runtime_that_ends_the_connection_at_the_pauses_costs_them_alone() {
    let root = program_root(Some(&declaring(45)));
    let ended = || up_to_the_pauses().request(|_| ScriptedAnswer::Close);
    let older = || {
        vec![
            ended(),
            then_the_rest(ScriptedConnection::new(), no_candidates),
        ]
    };

    let whole = diagnosed_over(&root, in_time, older());
    assert_eq!(
        whole.answer["suspended"],
        report(Path::new("neutral"))["suspended"],
        "{:#}",
        whole.answer
    );
    assert!(marks(&whole.answer).is_empty(), "{:#}", whole.answer);
    assert!(whole.warnings.is_empty(), "{:?}", whole.warnings);
    assert_eq!(
        whole.explanations,
        [asked_for_pauses(), asked_for_candidates()]
    );

    let without = diagnosed_over(&root, late, older());
    let mut marked = marks(&without.answer);
    marked.sort_unstable();
    assert_eq!(
        marked,
        [
            "incomplete",
            "suspended_detail_incomplete",
            "suspended_detail_missing",
            "suspended_incomplete"
        ],
        "{:#}",
        without.answer
    );
    assert_eq!(without.answer["not_run"], json!([]), "{:#}", without.answer);
    assert_eq!(without.warnings, ["runtime_operation_unsupported"]);

    let other = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("another owner epoch")
        .transport();
    let lost = diagnosed_over(
        &root,
        late,
        vec![ended(), ScriptedConnection::in_other_epoch(other)],
    );
    let mut marked = marks(&lost.answer);
    marked.sort_unstable();
    assert_eq!(
        marked,
        [
            "incomplete",
            "runs_grouped_incomplete",
            "runs_incomplete",
            "suspended_detail_incomplete",
            "suspended_detail_missing",
            "suspended_incomplete"
        ],
        "neither the errors page nor failures_grouped: {:#}",
        lost.answer
    );
    assert!(lost.answer.get("not_run").is_none(), "{:#}", lost.answer);
}
