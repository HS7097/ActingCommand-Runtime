// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 (since 0.12.206; `contracts/ledger-observer.md` §11.12, `contracts/problem-report.md`):
// what `report export` and `run evidence` say of a run whose records were taken out of the ledger. On a
// real Runtime host started on a closed formal root of five runs by hand, four of two steps each and one
// that ended without a step, read before and after the records were taken out.
// - With every record there (format 2) the report says what it always said: of the run without a step
//   that no step, no target and no geometry observation was recorded, and of no run that anything was
//   reclaimed.
// - On the same root of format 3 the run without a step, of which the ledger has no row, is reported as
//   before, byte for byte but for the status read and the manifest's digest of it.
// - A run whose step and recognition records are gone is no more "none recorded": its section says how
//   many of each class were taken out, how far that is and when, and of the step, the targets and the
//   geometry it did not find that they were reclaimed; its parts carry `reclaimed` as `run show` has it.
// - The same run whose row does not read is "not known" in each of the three places, with the code.
// - Of a run without its first step alone the page of the first step found is not called the page the
//   run started on.
// - A step whose own recognition is gone, with an earlier step's left, gets no target: not in `run
//   evidence` and not in the report, which then has no target of its failing step to show.
// On a second root, of two runs: a run's first step, which has none before it, whose own recognition is
// gone and for which one of another page is left, gets no target either, in both; the step that starts the
// application, whose own recognized no page, keeps it while a later one is gone.
// And a Runtime that stops still answers what was reclaimed, as it does its other reads of the ledger.
//
// Real formal roots, fixed record times, no sleep. The records are taken out and the rows written by
// `gate_285_r9a`'s helpers.

use super::gate_285_r9a::{AT, MEMBER, PAGE, of_class, row_line, stepped, take_out};
use super::gate_468_s5::{Records, Run, connect_lab, open_records, start};
use super::*;
use actingcommand_contract::{RecognizedTarget, RecognizedTargetRole, RequestId};
use actingcommand_lab_ops::report::{self, Installed, Mask, Request, RuntimeSource, View};
use actingcommand_runtime_client::RuntimeClient;
use serde_json::{Value, json};
use std::io::Read;

/// What the page says, and always said, of a run of which nothing was ever recorded.
const NONE_RECORDED: [&str; 3] = [
    "- Step / 步骤: none recorded (the run ended before its first step, or its steps could not be \
     read)\n",
    "- Targets / 目标 (none recorded / 没有记录)\n",
    "- Display / 显示: no geometry observation recorded\n",
];

/// The report of one run: the run's id, and the archive's entries by their file names.
struct Report {
    run_id: String,
    entries: BTreeMap<String, Vec<u8>>,
}

impl Report {
    /// The report of the run `request` started, written through `client` as `report export --view run`
    /// writes it, nothing masked, at a fixed time.
    fn of(client: &RuntimeClient, request: RequestId) -> Self {
        let out = TempDir::new().expect("the output folder");
        let id = json!(request)
            .as_str()
            .expect("a request id is text")
            .to_owned();
        let exported = report::export(
            &RuntimeSource::new(client, unreached_deadline()),
            &Request {
                view: View::Run(id),
                out: out.path().to_path_buf(),
                now_unix_ms: AT,
                max_bytes: report::DEFAULT_MIB * report::MIB,
                frames: true,
            },
            &Installed {
                versions: json!({}),
                warnings: Vec::new(),
            },
            &Mask::new(None, &[]),
        )
        .unwrap_or_else(|outcome| panic!("the report is written: {outcome}"));
        let bytes = fs::read(&exported.path).expect("the archive");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("the archive is a zip");
        let mut entries = BTreeMap::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).expect("an entry");
            let name = entry.name().rsplit('/').next().expect("a name").to_owned();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).expect("its bytes");
            entries.insert(name, content);
        }
        Self {
            run_id: exported.runs[0]["run_id"]
                .as_str()
                .expect("a run id")
                .to_owned(),
            entries,
        }
    }

    fn page(&self) -> &str {
        std::str::from_utf8(&self.entries["SUMMARY.md"]).expect("the summary page is text")
    }

    fn document(&self, name: &str) -> Value {
        serde_json::from_slice(&self.entries[name]).expect("an entry's JSON")
    }

    /// The run's row of the summary's data.
    fn data(&self) -> Value {
        self.document("summary.json")["runs"][0].clone()
    }

    /// The page has each of `lines`, and none of the sentences that say there never was a record.
    fn says(&self, lines: &[&str]) {
        let page = self.page();
        for line in lines {
            assert!(page.contains(line), "{line}\n{page}");
        }
        for never in [
            "none recorded",
            "没有记录",
            "the run ended before its first step",
        ] {
            assert!(!page.contains(never), "{never}\n{page}");
        }
    }

    /// Every part about the run carries `said`, what was reclaimed of its records.
    fn carries(&self, said: &Value) {
        assert_eq!(&self.data()[MEMBER], said, "summary.json");
        for name in ["run.json", "steps.json", "scores.json", "geometry.json"] {
            assert_eq!(&self.document(name)[MEMBER], said, "{name}");
        }
    }
}

#[test]
fn said_what_is_gone_of_a_run_is_called_reclaimed_or_not_known_and_never_none_recorded() {
    let root = TempDir::new().expect("the state root");
    let (mut records, database) = open_records(&root);
    let instance = records.instance();
    let [emptied, unread, late, headless] = [(); 4].map(|()| stepped(&mut records, instance));
    let stepless = records.run(instance);
    records.by_hand(&stepless);
    records.admitted(&stepless);
    records.ended(&stepless, TaskOutcome::Success);
    records.ledger.close().expect("close the fixture's writer");
    drop(database);
    let runs = [
        emptied.request,
        unread.request,
        late.request,
        headless.request,
        stepless.request,
    ];

    // Every record is there. This start also takes the planning signals past the fixture's records, so
    // the next one needs none of them.
    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let before = runs.map(|run| Report::of(&client, run));
    let evidence = row_line(&client, &root, "run evidence", &json!(late.request));
    drop(client);
    host.close().expect("close the Runtime host");
    for report in &before {
        assert!(!report.page().contains("Reclaimed"), "{}", report.page());
        for (name, bytes) in &report.entries {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains("\"reclaimed\""), "{name}: {text}");
        }
    }
    let started =
        format!("- Step / 步骤: 1 (started on page `{PAGE}`; the run started on page `{PAGE}`)\n");
    for report in &before[..4] {
        for line in [started.as_str(), "(from the recognition record:"] {
            assert!(report.page().contains(line), "{line}\n{}", report.page());
        }
        assert_eq!(report.data()["run_started_on_page"], json!(PAGE));
    }
    for line in NONE_RECORDED {
        assert!(
            before[4].page().contains(line),
            "{line}\n{}",
            before[4].page()
        );
    }
    for step in 0..2_usize {
        assert_ne!(
            evidence["steps"][step]["targets"],
            json!([]),
            "setup: {evidence}"
        );
    }

    // Two runs lose every step and recognition record, one of them with a row no build writes; one its
    // second recognition, one its first step.
    let gone = [
        &emptied.steps[..],
        &emptied.recognitions[..],
        &unread.steps[..],
        &unread.recognitions[..],
        &late.recognitions[1..],
        &headless.steps[..2],
    ]
    .concat();
    take_out(
        &root,
        &gone,
        &[
            (before[0].run_id.as_str(), "steps", "done", 4),
            (before[0].run_id.as_str(), "observations", "done", 2),
            (before[1].run_id.as_str(), "steps", "done", -1),
            (before[2].run_id.as_str(), "observations", "partial", 1),
            (before[3].run_id.as_str(), "steps", "partial", 2),
        ],
    );
    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let after = runs.map(|run| Report::of(&client, run));
    let evidence_after = row_line(&client, &root, "run evidence", &json!(late.request));

    // No step, no target, no geometry: reclaimed, with how many and when.
    after[0].says(&[
        "- Reclaimed / 已回收: 4 of its step records were taken out of the ledger because their \
         look-back is over (what was due is taken out, 2025-07-10 11:34:20Z) / \
         逐步经过的记录到期，已从账本收走 4 条（到期该收的收完了，2025-07-10 11:34:20Z）\n",
        "- Reclaimed / 已回收: 2 of its frame and sample records were taken out of the ledger because \
         their look-back is over (what was due is taken out, 2025-07-10 11:34:20Z) / \
         逐帧识别和采样的记录到期，已从账本收走 2 条（到期该收的收完了，2025-07-10 11:34:20Z）\n",
        "- Step / 步骤: reclaimed: none found, ",
        "已回收：没有找到步骤，它的逐步经过已从账本收走，不等于它没走到第一步\n",
        "- Targets / 目标 (reclaimed: none found, ",
        "- Display / 显示: reclaimed: no geometry observation of this run was found, ",
    ]);
    after[0].carries(&json!({
        "classes": [of_class("steps", "done", 4), of_class("observations", "done", 2)],
    }));

    // The same, and what the ledger says of it does not read.
    after[1].says(&[
        "was not read (`ledger_reclaimed_run_unreadable`) / 说不清",
        "- Step / 步骤: not known: none found, ",
        "说不清：没有找到步骤，是不是已被回收也没读出来\n",
        "- Targets / 目标 (not known: none found, ",
        "- Display / 显示: not known: no geometry observation of this run was found, ",
    ]);
    after[1].carries(&json!({
        "classes": [],
        "unread_code": "ledger_reclaimed_run_unreadable",
    }));

    // The last step's own recognition is gone: the earlier step's is not given for it.
    let observations = json!({"classes": [of_class("observations", "partial", 1)]});
    after[2].says(&[
        started.as_str(),
        "- Targets / 目标 (reclaimed: none found, ",
    ]);
    after[2].carries(&observations);
    assert_eq!(after[2].document("scores.json")["recognition"], Value::Null);
    let mut expected = evidence;
    expected["steps"][1]["targets"] = json!([]);
    expected[MEMBER] = observations;
    assert_eq!(evidence_after, expected);
    assert_eq!(
        after[2].document("steps.json")["steps"],
        expected["steps"],
        "the report's steps are run evidence's"
    );

    // The first step is gone: the step the run ended in is found, the page it started on is not.
    let first_found = format!(
        "- Step / 步骤: 1 (started on page `{PAGE}`; the first of its steps still found started on \
         page `{PAGE}` / 还找得到的第一步从 `{PAGE}` 页开始)\n"
    );
    let page = after[3].page();
    for line in [
        first_found.as_str(),
        "(stopped after a part, 2025-07-10 11:34:20Z)",
        "(from the recognition record:",
    ] {
        assert!(page.contains(line), "{line}\n{page}");
    }
    assert_eq!(after[3].data()["run_started_on_page"], Value::Null);

    // The run nothing was reclaimed of: what was not found was never recorded, and it is still said so.
    for (name, bytes) in &before[4].entries {
        // The status read names the ledger's head, which each start moves, and the manifest its digest.
        if name == "run.json" || name == "manifest.json" {
            continue;
        }
        assert_eq!(
            String::from_utf8_lossy(&after[4].entries[name]),
            String::from_utf8_lossy(bytes),
            "{name}"
        );
    }
    assert!(after[4].document("run.json").get(MEMBER).is_none());

    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the Runtime host");
}

/// Another page than [`PAGE`], which a run's entry saw before its first step.
const ENTRY: &str = "neutral/entry";
/// The page a step starts from before any page was recognized.
const UNRECOGNIZED: &str = "<unrecognized>";

/// A recognition of `run` that matched `page`, or none, with one target named after what it matched: the
/// record's sequence.
fn recognized(records: &mut Records, run: &Run, page: Option<&str>) -> u64 {
    let candidate = page.unwrap_or(PAGE);
    records
        .fact(
            run,
            TaskSemanticFact::RecognitionCompleted {
                candidate_pages: vec![candidate.to_owned()],
                matched_page: page.map(str::to_owned),
                frame_width: 1_280,
                frame_height: 720,
                targets: vec![RecognizedTarget {
                    target_id: candidate.to_owned(),
                    role: RecognizedTargetRole::Required,
                    passed: page.is_some(),
                    region: None,
                }],
                candidate_scores: None,
            },
        )
        .sequence()
}

/// Step `step_index` of `run` from `from_page`, finished on [`PAGE`] after what `inside` records while it
/// runs, whose sequence it gives back.
fn step(
    records: &mut Records,
    run: &Run,
    (step_index, from_page): (u32, &str),
    inside: impl FnOnce(&mut Records) -> u64,
) -> u64 {
    let operation_label = format!("neutral.step.{step_index}");
    records.fact(
        run,
        TaskSemanticFact::StepStarted {
            step_index,
            operation_label: operation_label.clone(),
            from_page: from_page.to_owned(),
            phase: None,
            external: None,
        },
    );
    let arrived = inside(records);
    records.fact(
        run,
        TaskSemanticFact::StepFinished {
            step_index,
            operation_label,
            page_label: PAGE.to_owned(),
            phase: None,
        },
    );
    arrived
}

#[test]
fn said_a_first_step_is_given_no_recognition_of_another_page_for_its_own() {
    let root = TempDir::new().expect("the state root");
    let (mut records, database) = open_records(&root);
    let instance = records.instance();

    // Its entry recognized another page, then the page its one step starts from.
    let entered = records.run(instance);
    records.by_hand(&entered);
    records.admitted(&entered);
    recognized(&mut records, &entered, Some(ENTRY));
    let own = recognized(&mut records, &entered, Some(PAGE));
    step(&mut records, &entered, (0, PAGE), |_| 0);
    records.ended(&entered, TaskOutcome::Success);

    // Its entry recognized no page, so its first step starts the application, and a second one goes on
    // from the page the first arrived on.
    let launched = records.run(instance);
    records.by_hand(&launched);
    records.admitted(&launched);
    recognized(&mut records, &launched, None);
    let arrived = step(&mut records, &launched, (0, UNRECOGNIZED), |records| {
        recognized(records, &launched, Some(PAGE))
    });
    step(&mut records, &launched, (1, PAGE), |_| 0);
    records.ended(&launched, TaskOutcome::Success);

    records.ledger.close().expect("close the fixture's writer");
    drop(database);
    let runs = [entered.request, launched.request];
    let evidence = |client: &RuntimeClient| {
        runs.map(|run| row_line(client, &root, "run evidence", &json!(run)))
    };
    let target = |page: &str, matched: bool| json!([{"target": page, "matched": matched}]);

    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let before = evidence(&client);
    drop(client);
    host.close().expect("close the Runtime host");
    let [first, second] = &before;
    assert_eq!(first["steps"][0]["targets"], target(PAGE, true), "{first}");
    assert_eq!(
        second["steps"][0]["targets"],
        target(PAGE, false),
        "{second}"
    );
    assert_eq!(
        second["steps"][1]["targets"],
        target(PAGE, true),
        "{second}"
    );

    let run_id = |answer: &Value| answer["run_id"].as_str().expect("a run id").to_owned();
    take_out(
        &root,
        &[own, arrived],
        &[
            (run_id(first).as_str(), "observations", "partial", 1),
            (run_id(second).as_str(), "observations", "partial", 1),
        ],
    );
    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let after = evidence(&client);
    let said = json!({"classes": [of_class("observations", "partial", 1)]});
    let mut expected = before.clone();
    // The entry's other page is left, and is not the first step's; the unmatched one still is.
    expected[0]["steps"][0]["targets"] = json!([]);
    expected[1]["steps"][1]["targets"] = json!([]);
    for answer in &mut expected {
        answer[MEMBER] = said.clone();
    }
    assert_eq!(after, expected);

    // Nor are the other page's in the report of the run.
    let report = Report::of(&client, entered.request);
    report.says(&["- Targets / 目标 (reclaimed: none found, "]);
    report.carries(&said);
    let scores = report.document("scores.json");
    assert_eq!(scores["step"], json!(0), "{scores}");
    assert_eq!(scores["recognition"], Value::Null, "{scores}");

    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the Runtime host");
}

#[test]
fn said_a_runtime_that_stops_still_answers_what_was_reclaimed() {
    let root = TempDir::new().expect("the state root");
    let host = start(&root, |config| config);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let connection = ConnectionId::new(285).expect("connection");
    let ask = |operation: RuntimeOperation| {
        host.process_request_for_test(&runtime_request(&ids, operation), connection)
            .expect("a receipt")
    };
    // Each ask waits for work in flight itself, so a few are enough once the start's own work ends.
    let target = host.runtime_info().shutdown_target();
    let accepted = (0..16).any(|_| {
        ask(RuntimeOperation::RequestShutdown { target }).state() == RuntimeReceiptState::Admitted
    });
    assert!(accepted, "the shutdown is accepted");
    assert!(host.is_shutdown_requested().expect("stopping"));

    // A request that is none of the reads a stopping Runtime answers.
    let refused = ask(RuntimeOperation::LedgerHoldView);
    assert_eq!(
        refused.error_projection().expect("a refusal").code,
        RuntimeErrorCode::RuntimeUnavailable,
        "{refused:?}"
    );
    let run = *ids.mint_run_id().expect("a run id").transport();
    let answered = ask(RuntimeOperation::ReclaimedRuns { runs: vec![run] });
    assert_eq!(
        answered.state(),
        RuntimeReceiptState::Completed,
        "{answered:?}"
    );
    assert!(
        matches!(
            answered.result(),
            Some(RuntimeResult::ReclaimedRunsRead { view }) if view.runs.is_empty()
        ),
        "{answered:?}"
    );
    host.close().expect("close the Runtime host");
}
