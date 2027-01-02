// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R5 (`contracts/ledger-maintenance.md`, "Writing reclaimed records back", "Putting the new
// database in its place", "Putting the old one back"): records written back into a ledger from the one it
// was made from, and what a database says of itself and of what it was given since.
// - (a) What is named by sequence, run or type is written back as it was, with every row of it, and told
//   as there: bits, counts and runs are those of what is still gone. Named again nothing is written.
// - (b) With every record back nothing is told as gone, the facts are whole, and a Runtime's writer opens
//   it; before the last one is, the place of the facts stays where it is.
// - (c) Another old database, another plan, other columns and a record that is none write nothing.
// - (d) A damaged record of the old database ends it, and the segments before it stay.
// - (e) Stopped, it leaves whole segments, and the same request goes on with the others.
// - (f) Rows that say what was reclaimed and are broken or gone are written anew by the plan, unless a
//   record is missing that it did not let go, or the counts say another number.
// - (g) Of what was written since, the records a start writes of itself may be lost, and any other one is
//   listed with its type and its key, as many as were asked for; all are counted by type.
// - (h) A count of the old ledger that is another ends the writing of a new one before its other tables.
// - (i) Every statement passes the plan rule.
// - (j) A record whose columns, links, artifacts or frame index rows are not what its own bytes give is
//   not written back, and nothing of its segment is; which one it is is told.
// - (k) What a start records again of what was set before may be lost where it says the same as the other
//   database does, and not where it says anything else; so may what a start publishes of its own
//   instances, the signals it or an evaluation finds again, a binding under another name and a failure of
//   no run that did nothing. Each of them but the binding with one thing another may not.
//
// The ledgers are `as_written` of `gate_285_r4` and one with two runs in it, both of records as they are
// written: what is written back is held against the record's own bytes, so no column may be set by hand. A
// segment is 64 records here. No clock, no sleep.

use super::*;
use crate::global::sqlite::reclaimed::read_bits;
use crate::global::sqlite::usage_tally::segment_of;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    CapturePayloadDraft, DiagnosticCode, DiagnosticDetailDraft, EffectDisposition,
    ExecutionBackendProvenance, FactObservation, FactScalar, InstanceBindingSource,
    LedgerPayloadDraft, PolicyPayloadDraft, PolicyPlanningSignalEventData,
    PolicyPlanningSignalKind, RecoveryLadderOutcome, RecoveryReason, RunId, RuntimeFactRecord,
    RuntimeFactScope, TaskEntryRecognitionPhase, TaskOutcome, TaskPayloadDraft, TaskSemanticFact,
};
use rusqlite::types::Value;

/// When the records were written back.
const RESTORED_MS: u64 = WRITTEN_MS + 1;
/// The tables with rows of single records.
const ROWS_OF_RECORDS: [&str; 4] = [
    "ledger_events",
    "ledger_links",
    "ledger_artifacts",
    "ledger_frame_refs",
];

/// The database of a state root, opened to be written.
fn opened(root: &TempDir) -> RuntimeDatabase {
    RuntimeDatabase::open_existing_for_start(root.path()).expect("the root's database")
}

/// The database in `folder`, read with the key of `root`.
fn read_with_the_key_of(root: &TempDir, folder: &Path) -> RuntimeDatabase {
    let operation = DatabaseLocation::OpenExistingDatabase.location();
    RuntimeDatabase::open_with_key_of(root.path(), folder, operation).expect("a database")
}

fn goes_of(plan: &LedgerReclaimPlan) -> Vec<u64> {
    (1..=plan.head_sequence)
        .filter(|sequence| plan.removes(*sequence))
        .collect()
}

/// What is asked for by sequences alone.
fn of_sequences(sequences: &[u64]) -> LedgerReclaimRestoreInputs<'_> {
    LedgerReclaimRestoreInputs {
        sequences,
        runs: &[],
        kinds: &[],
        plan: None,
        at_unix_ms: RESTORED_MS,
    }
}

fn written_back(
    database: &RuntimeDatabase,
    old: &RuntimeDatabase,
    inputs: &LedgerReclaimRestoreInputs<'_>,
) -> GlobalLedgerResult<LedgerReclaimRestored> {
    let watch = LedgerReclaimWatch::new(|_| false);
    super::super::super::restore(database, old, inputs, &watch)
}

/// The rows of `table` of the records `sequences`, value for value.
fn rows_of(connection: &Connection, table: &str, sequences: &[u64]) -> Vec<String> {
    let listed = sequences
        .iter()
        .map(|sequence| encode(*sequence).to_string())
        .collect::<Vec<_>>()
        .join(",");
    let mut statement = connection
        .prepare(&format!(
            "SELECT * FROM {table} WHERE sequence IN ({listed})"
        ))
        .expect("the rows of the records");
    let columns = statement.column_count();
    let mut rows = statement
        .query_map([], |row| {
            (0..columns)
                .map(|column| row.get::<_, Value>(column))
                .collect::<rusqlite::Result<Vec<Value>>>()
        })
        .expect("the rows of the records")
        .map(|row| format!("{:?}", row.expect("a row")))
        .collect::<Vec<String>>();
    rows.sort_unstable();
    rows
}

/// How often what the reclaiming goes by was changed.
fn generation(root: &TempDir) -> i64 {
    number(
        &raw(&root.path().join(DATABASE_FILE)),
        "SELECT generation FROM ledger_reclaim_state",
    )
}

/// More records of a ledger that is laid out already, from `first` on.
fn more(database: &Arc<RuntimeDatabase>, first: u64) -> Book {
    Book {
        database: Arc::clone(database),
        root: tempfile::tempdir().expect("a folder"),
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        fingerprinter: Sha256SecretFingerprinter::new(STATE_KEY).expect("fingerprinter"),
        first,
        events: Vec::new(),
        sql: Vec::new(),
    }
}

/// A runtime fact `key`, as the Runtime records one.
fn recorded(book: &mut Book, key: &str) -> u64 {
    recorded_as(book, key, FactValue::Integer(1))
}

fn recorded_as(book: &mut Book, key: &str, value: FactValue) -> u64 {
    let record = RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: key.to_owned(),
        value,
        observed_at_unix_ms: NOW_MS,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let payload = RuntimePayloadDraft::fact_recorded(record, AuditInput::new());
    book.push(NOW_MS, runtime(), payload.into())
}

/// How a run's entry went, a step of it.
const ENTRY: &str = "task.entry_preflight";

/// A ledger of records as they are written, of more than two segments, and what is in it beside those of
/// no run.
struct Runs {
    fixture: Fixture,
    /// The run that succeeded and the one that failed.
    done: String,
    failed: String,
    /// The record with a row of the frame index.
    naming: u64,
}

fn runs_as_written() -> Runs {
    let mut book = Book::new();
    let owner = book.owner();
    book.measured(owner);
    book.start(AT_MS);
    let naming = names_a_frame(&mut book);
    let done = ended_run(&mut book, TaskOutcome::Success);
    for _ in 0..50 {
        book.measured(owner);
        book.published("fixture_level");
        book.neutral(AT_MS);
    }
    let failed = ended_run(&mut book, TaskOutcome::Failure);
    let owner = book.owner();
    book.observed(owner, AT_MS);
    book.start(AT_MS);
    let line = book.starts_again();
    book.append();
    Runs {
        fixture: book.closed(line),
        done,
        failed,
        naming,
    }
}

/// The record of a duplicate, which names the frame it was held against.
fn names_a_frame(book: &mut Book) -> u64 {
    let ids = &book.ids;
    let duplicate = EventLinksDraft::default()
        .with_request_id(ids.mint_request_id().expect("a request id"))
        .with_correlation_id(ids.mint_correlation_id().expect("a correlation id"))
        .with_frame_id(ids.mint_frame_id().expect("a frame id"));
    let original =
        EventLinksDraft::default().with_frame_id(ids.mint_frame_id().expect("another frame id"));
    let payload =
        CapturePayloadDraft::dedup_window_preserving_material(&original, 1_000, AuditInput::new());
    let origin = EventOrigin::new(
        EventSource::System,
        OriginModule::CapturePipeline,
        EventActor::System,
    );
    book.linked(AT_MS, origin, duplicate, payload.into())
}

/// The records of a run that ended as `end`: two of how its entry went, the request of a frame between
/// them, and its terminal.
fn ended_run(book: &mut Book, end: TaskOutcome) -> String {
    let ids = &book.ids;
    let run = ids.mint_run_id().expect("a run id");
    let links = EventLinksDraft::default()
        .with_instance_id(ids.mint_instance_id().expect("an instance id"))
        .with_request_id(ids.mint_request_id().expect("a request id"))
        .with_correlation_id(ids.mint_correlation_id().expect("a correlation id"))
        .with_task_id(ids.mint_task_id().expect("a task id"))
        .with_run_id(run);
    let of_a_frame = links
        .clone()
        .with_frame_id(ids.mint_frame_id().expect("a frame id"));
    let entry = || {
        TaskPayloadDraft::semantic(
            TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::Initial,
                required_pages: vec!["neutral/home".to_owned()],
                matched_page: Some("neutral/home".to_owned()),
                matched: true,
            },
            AuditInput::new(),
        )
    };
    let look = CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new());
    let terminal = TaskPayloadDraft::semantic(
        TaskSemanticFact::TerminalCommitted {
            task_result: end,
            final_page: None,
            executed_steps: Some(0),
            outcome: (end == TaskOutcome::Failure).then(|| Outcome::relayed("capture_failed")),
            failure_severe: false,
            scheduling_disposition: None,
            task_timing: None,
            external_result: None,
        },
        AuditInput::new(),
    );
    let records: [(EventLinksDraft, EventPayloadDraft); 4] = [
        (links.clone(), entry().into()),
        (of_a_frame, look.into()),
        (links.clone(), entry().into()),
        (links, terminal.into()),
    ];
    for (links, payload) in records {
        book.linked(AT_MS, runtime(), links, payload);
    }
    match serde_json::to_value(run.transport()).expect("the run's id") {
        serde_json::Value::String(text) => text,
        other => panic!("an id is a text: {other}"),
    }
}

/// The records of how the entry of `run` went.
fn entries_of(connection: &Connection, run: &str) -> Vec<u64> {
    stored_sequences(
        connection,
        &format!(
            "ledger_events WHERE event_type='{ENTRY}' AND sequence IN (SELECT sequence FROM ledger_links WHERE run_id='{run}')"
        ),
    )
}

#[test]
fn r5_a_what_is_named_is_written_back_as_it_was_and_told_as_there() {
    use LedgerReclaimCheck as Check;
    let Runs {
        fixture,
        done,
        failed: failed_run,
        naming,
    } = runs_as_written();
    let written = written(&fixture, fixture.plan());
    let plan = &written.plan;
    let goes = goes_of(plan);
    assert!(plan.removes(naming), "{plan:?}");
    let old = raw(&fixture.root.path().join(DATABASE_FILE));
    let of_done = entries_of(&old, &done);
    assert_eq!(of_done.len(), 2);

    // By its sequence the one the frame index knows, one of the two steps of a run, and a record that
    // never went; a run whole; and the measurements of the first segment.
    let stays = (1..=plan.head_sequence)
        .find(|sequence| !plan.removes(*sequence))
        .expect("a record that stays");
    let named = [naming, of_done[0], stays];
    let runs = [identifier::<RunId>(&failed_run).expect("a run id")];
    let kinds = [LedgerReclaimStretch {
        event_type: EventType::PerformanceSummary,
        from_sequence: 1,
        to_sequence: 64,
    }];
    let mut wanted = BTreeSet::from(named);
    wanted.extend(stored_sequences(
        &old,
        &format!("ledger_links WHERE run_id='{failed_run}'"),
    ));
    wanted.extend(
        stored_sequences(&old, "ledger_events WHERE event_type='performance.summary'")
            .into_iter()
            .filter(|sequence| *sequence <= 64),
    );
    let (back, there) = wanted
        .into_iter()
        .partition::<Vec<u64>, _>(|sequence| plan.removes(*sequence));
    assert!(back.len() > 15 && there.len() > 1, "{back:?} {there:?}");
    let segments = back
        .iter()
        .map(|sequence| segment_of(*sequence))
        .collect::<BTreeSet<u64>>();
    assert!(segments.len() > 1, "{segments:?}");

    let root = written.as_root(&fixture);
    let before = there_and_gone(&raw(&root.path().join(DATABASE_FILE)));
    let inputs = LedgerReclaimRestoreInputs {
        sequences: &named,
        runs: &runs,
        kinds: &kinds,
        plan: None,
        at_unix_ms: RESTORED_MS,
    };
    let (first, again) = {
        let database = opened(&root);
        let answer =
            || written_back(&database, &fixture.database, &inputs).expect("they are written back");
        (answer(), answer())
    };
    let listed = back
        .iter()
        .map(|sequence| encode(*sequence).to_string())
        .collect::<Vec<_>>()
        .join(",");
    let bytes = number(
        &old,
        &format!(
            "SELECT SUM(length(canonical_record)) FROM ledger_events WHERE sequence IN ({listed})"
        ),
    );
    let expected = LedgerReclaimRestored {
        restored: LedgerReclaimAmount {
            records: back.len() as u64,
            bytes: bytes as u64,
        },
        there_already: there.len() as u64,
        rewritten_segments: 0,
        generation: 1 + segments.len() as u64,
        facts_before_sequence: Some(plan.fact_watermark),
        stopped: false,
    };
    assert_eq!(first, expected);
    assert_eq!(
        again,
        LedgerReclaimRestored {
            restored: LedgerReclaimAmount::default(),
            there_already: (back.len() + there.len()) as u64,
            ..expected
        }
    );

    let new = raw(&root.path().join(DATABASE_FILE));
    for table in ROWS_OF_RECORDS {
        let rows = rows_of(&new, table, &back);
        assert_eq!(rows, rows_of(&old, table, &back), "{table}");
        let expected = match table {
            "ledger_events" | "ledger_links" => back.len(),
            "ledger_frame_refs" => 1,
            _ => rows.len(),
        };
        assert_eq!(rows.len(), expected, "{table}");
    }
    assert_eq!(
        number(&new, "SELECT SUM(records) FROM ledger_reclaimed"),
        (goes.len() - back.len()) as i64
    );
    // What is there and what is gone are together what they were.
    assert_eq!(there_and_gone(&new), before);
    let told = new
        .prepare("SELECT run_id,class,records,at_unix_ms FROM ledger_reclaimed_runs ORDER BY run_id,class")
        .expect("the runs")
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .expect("the runs")
        .collect::<Result<Vec<_>, _>>()
        .expect("the runs");
    // Of the one run a step is still gone, and of the other nothing is.
    let row = |class: &str, at: u64| (done.clone(), class.to_owned(), 1_i64, encode(at));
    assert_eq!(
        told,
        [row("observations", WRITTEN_MS), row("steps", RESTORED_MS)]
    );
    drop(new);

    // Held against the old database as a new one is: every record that is there is the same, in every
    // table, and the counts and the runs are those of what is gone. Only that it is less than the build
    // left out is another thing, and how often it was changed.
    let comparison = written.compared(&fixture, root.path(), &side(&fixture), None);
    assert_eq!(
        failed(&comparison),
        [Check::RecordsAccounted, Check::ReclaimedTold],
        "{comparison:?}"
    );
    assert_eq!(
        found(&comparison, Check::ReclaimedTold),
        "table=ledger_reclaim_state"
    );
}

#[test]
fn r5_b_with_every_record_back_nothing_is_gone_and_a_writer_opens_it() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let plan = &written.plan;
    let goes = goes_of(plan);
    assert!(
        goes.len() > 90 && plan.fact_watermark >= goes[0],
        "{plan:?}"
    );
    let root = written.as_root(&fixture);
    {
        let database = opened(&root);
        let most = written_back(&database, &fixture.database, &of_sequences(&goes[1..]))
            .expect("all but one");
        assert_eq!(
            (most.restored.records, most.facts_before_sequence),
            (goes.len() as u64 - 1, Some(plan.fact_watermark))
        );
        let last = written_back(&database, &fixture.database, &of_sequences(&goes))
            .expect("the last one too");
        assert_eq!(
            (
                last.restored.records,
                last.there_already,
                last.facts_before_sequence
            ),
            (1, goes.len() as u64 - 1, None)
        );
    }
    {
        let new = raw(&root.path().join(DATABASE_FILE));
        for table in [
            "ledger_reclaimed",
            "ledger_reclaimed_counts",
            "ledger_reclaimed_runs",
            "ledger_reclaim_state WHERE facts_before_sequence IS NOT NULL",
        ] {
            let rows = number(&new, &format!("SELECT COUNT(*) FROM {table}"));
            assert_eq!(rows, 0, "{table}");
        }
        assert_eq!(
            stored_sequences(&new, "ledger_events"),
            (1..=plan.head_sequence).collect::<Vec<_>>()
        );
    }
    let limits = MaintenanceLimits::default();
    let deadline = limits.deadline().expect("deadline");
    LedgerMaintenance::acquire(root.path(), true, limits, deadline)
        .expect("maintenance owner")
        .open_writer(Arc::new(opened(&root)), OWNER.into())
        .expect("a writer, which checks the newest records and their chain")
        .close()
        .expect("close the writer");
}

#[test]
fn r5_c_another_old_database_plan_or_record_writes_nothing() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let goes = goes_of(&written.plan);
    let head = written.plan.head_sequence;
    let root = written.as_root(&fixture);
    let database = opened(&root);
    let refused = |database: &RuntimeDatabase,
                   old: &RuntimeDatabase,
                   inputs: &LedgerReclaimRestoreInputs<'_>| {
        let refused = written_back(database, old, inputs).expect_err("nothing is written back");
        let name = refused
            .outcome_values()
            .and_then(|outcome| outcome.value("name"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        (refused.code().to_owned(), name)
    };
    let mismatch = |name: &str| {
        (
            "ledger_reclaim_source_mismatch".to_owned(),
            Some(name.to_owned()),
        )
    };
    let one = of_sequences(&goes[..1]);

    // The ledger that has every record, one that has not in the place of the old one, and one of another
    // state root.
    let whole = read_with_the_key_of(&fixture.root, fixture.root.path());
    assert_eq!(refused(&fixture.database, &whole, &one), mismatch("format"));
    let new = read_with_the_key_of(&root, written.folder.path());
    assert_eq!(refused(&database, &new, &one), mismatch("old_format"));
    let other = as_written();
    let of_another = read_with_the_key_of(&root, other.root.path());
    assert_eq!(refused(&database, &of_another, &one), mismatch("old_head"));
    // A plan of another digest than the one that was carried out.
    let other_plan = LedgerReclaimRestoreInputs {
        plan: Some(("fixture", &written.plan)),
        ..one
    };
    assert_eq!(
        refused(&database, &fixture.database, &other_plan),
        mismatch("plan")
    );
    // No record of the ledger, and no run of it.
    let missing = ("ledger_record_missing".to_owned(), None::<String>);
    for sequence in [0, head + 1] {
        let sequences = [goes[0], sequence];
        assert_eq!(
            refused(&database, &fixture.database, &of_sequences(&sequences)),
            missing,
            "{sequence}"
        );
    }
    let nobody = [identifier::<RunId>("run_000000000000000000000000000000ff").expect("a run id")];
    let of_nobody = LedgerReclaimRestoreInputs {
        runs: &nobody,
        ..one
    };
    assert_eq!(refused(&database, &fixture.database, &of_nobody), missing);
    // A table that has come to have another column.
    raw(&root.path().join(DATABASE_FILE))
        .execute_batch("ALTER TABLE ledger_frame_refs ADD COLUMN fixture TEXT")
        .expect("another column");
    assert_eq!(
        refused(&database, &fixture.database, &one),
        mismatch("columns")
    );
    // The old database, after a Runtime went on in it.
    let mut since = more(&fixture.database, head + 1);
    since.neutral(NOW_MS);
    since.append();
    assert_eq!(
        refused(&database, &fixture.database, &one),
        mismatch("old_head")
    );

    drop(database);
    assert_eq!(generation(&root), 1);
    assert_eq!(
        number(
            &raw(&root.path().join(DATABASE_FILE)),
            "SELECT SUM(records) FROM ledger_reclaimed"
        ),
        goes.len() as i64
    );
}

#[test]
fn r5_d_a_damaged_record_ends_it_and_what_was_written_before_it_stays() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let goes = goes_of(&written.plan);
    let second = *goes
        .iter()
        .find(|sequence| segment_of(**sequence) == 1)
        .expect("a record of the second segment");
    let both = [goes[0], second];
    let whole = raw(&fixture.root.path().join(DATABASE_FILE))
        .query_row(
            "SELECT canonical_record FROM ledger_events WHERE sequence=?1",
            [encode(second)],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .expect("the record");
    change(
        &fixture,
        &format!(
            "UPDATE ledger_events SET canonical_record=X'00' WHERE sequence={}",
            encode(second)
        ),
    );

    let root = written.as_root(&fixture);
    let database = opened(&root);
    let refused = written_back(&database, &fixture.database, &of_sequences(&both))
        .expect_err("the second is damaged");
    assert_eq!(
        (refused.code(), refused.operation()),
        ("ledger_record_mismatch", "verify_sqlite_record"),
        "{refused}"
    );
    let there = stored_sequences(&raw(&root.path().join(DATABASE_FILE)), "ledger_events");
    assert!(there.contains(&both[0]) && !there.contains(&both[1]));
    assert_eq!(generation(&root), 2);

    fixture
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute(
            "UPDATE ledger_events SET canonical_record=?1 WHERE sequence=?2",
            rusqlite::params![whole, encode(second)],
        )
        .expect("as it was");
    let rest = written_back(&database, &fixture.database, &of_sequences(&both))
        .expect("the same request goes on");
    assert_eq!(
        (rest.restored.records, rest.there_already, rest.generation),
        (1, 1, 3)
    );
}

#[test]
fn r5_e_a_stop_leaves_whole_segments_and_the_same_request_goes_on() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let goes = goes_of(&written.plan);
    let of_the_first = goes
        .iter()
        .filter(|sequence| segment_of(**sequence) == 0)
        .count() as u64;
    let root = written.as_root(&fixture);
    let database = opened(&root);
    let all = of_sequences(&goes);

    // Before it began, and after its first segment.
    let at_once = LedgerReclaimWatch::new(|_| true);
    let stopped = super::super::super::restore(&database, &fixture.database, &all, &at_once)
        .expect("what was written");
    assert_eq!(
        stopped,
        LedgerReclaimRestored {
            stopped: true,
            ..LedgerReclaimRestored::default()
        }
    );
    let after_one = LedgerReclaimWatch::new(|progress| {
        progress.pass == LedgerReclaimPass::Restore && progress.sequence > 0
    });
    let stopped = super::super::super::restore(&database, &fixture.database, &all, &after_one)
        .expect("what was written");
    assert_eq!(
        (
            stopped.stopped,
            stopped.restored.records,
            stopped.generation
        ),
        (true, of_the_first, 2)
    );
    assert_eq!(
        number(
            &raw(&root.path().join(DATABASE_FILE)),
            "SELECT COUNT(*) FROM ledger_reclaimed WHERE segment=0"
        ),
        0
    );

    let rest = written_back(&database, &fixture.database, &all).expect("the others");
    assert_eq!(
        (rest.stopped, rest.there_already, rest.restored.records),
        (false, of_the_first, goes.len() as u64 - of_the_first)
    );
}

#[test]
fn r5_f_a_broken_row_of_what_was_reclaimed_is_written_anew_from_the_plan() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let plan = &written.plan;
    let goes = goes_of(plan);
    // A root whose row of the first segment does not add up and whose row of the second is gone.
    let broken = |sql: &str| {
        let root = written.as_root(&fixture);
        raw(&root.path().join(DATABASE_FILE))
            .execute_batch(&format!(
                "PRAGMA foreign_keys=OFF; UPDATE ledger_reclaimed SET records=records+1 WHERE segment=0; DELETE FROM ledger_reclaimed WHERE segment=1; {sql}"
            ))
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        root
    };
    let one = of_sequences(&goes[..1]);
    let by_the_plan = LedgerReclaimRestoreInputs {
        plan: Some((written.plan_sha256.as_str(), plan)),
        ..one
    };

    let root = broken("");
    let database = opened(&root);
    let refused = written_back(&database, &fixture.database, &one)
        .expect_err("which records are gone is not known");
    assert_eq!(refused.code(), "ledger_index_mismatch", "{refused}");
    let restored =
        written_back(&database, &fixture.database, &by_the_plan).expect("by the plan it is");
    assert_eq!(
        (
            restored.rewritten_segments,
            restored.restored.records,
            restored.generation
        ),
        (2, 1, 3)
    );
    let told = {
        let connection = database
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the shared connection");
        read_bits(&database, &connection, plan.head_sequence).expect("every row reads")
    };
    assert_eq!(
        told,
        bits(goes[1..].iter().copied(), plan.head_sequence),
        "what is gone, and nothing else"
    );

    // A record that stays by the plan and is not there, and counts that say another number.
    let stays = (goes[0]..plan.head_sequence)
        .find(|sequence| !plan.removes(*sequence))
        .expect("a record that stays");
    assert_eq!(segment_of(stays), 0);
    let lost = ["ledger_artifacts", "ledger_links", "ledger_events"]
        .map(|table| format!("DELETE FROM {table} WHERE sequence={}", encode(stays)))
        .join("; ");
    let other_counts = "UPDATE ledger_reclaimed_counts SET records=records+1 WHERE segment=0";
    for (sql, code) in [
        (lost.as_str(), "sequence_discontinuity"),
        (other_counts, "ledger_index_mismatch"),
    ] {
        let root = broken(sql);
        {
            let database = opened(&root);
            let refused = written_back(&database, &fixture.database, &by_the_plan)
                .expect_err("the plan does not tell it");
            assert_eq!(refused.code(), code, "{sql}: {refused}");
        }
        assert_eq!(generation(&root), 1, "{sql}");
    }
}

#[test]
fn r5_g_what_was_written_since_is_judged_record_by_record() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let head = written.built.head_sequence;
    let root = written.as_root(&fixture);
    let database = Arc::new(opened(&root));

    // What either database says of itself.
    let standing = |database: &RuntimeDatabase| {
        super::super::super::standing(database, LedgerLocation::LedgerReclaimSwap)
            .expect("what it says of itself")
    };
    let of_new = standing(&database);
    assert_eq!(
        (of_new.head_sequence, &of_new.head_sha256),
        (head, &written.built.head_sha256)
    );
    assert!(of_new.keeps_a_log);
    assert_eq!(
        of_new.origin,
        Some(LedgerReclaimOrigin {
            generation: 1,
            rule_version: u64::from(written.plan.rule_version),
            plan_sha256: Some(written.plan_sha256.clone()),
            source_head_sequence: Some(head),
            source_head_sha256: written.built.head_sha256.clone(),
            reclaimed_records: Some(written.built.removed.records),
        })
    );
    let of_old = standing(&fixture.database);
    assert_eq!(
        (of_old.head_sequence, of_old.origin.is_none()),
        (head, true)
    );
    // Of another root it does not read at all.
    let other = as_written();
    let of_another = read_with_the_key_of(&other.root, root.path());
    super::super::super::standing(&of_another, LedgerLocation::LedgerReclaimSwap)
        .expect_err("another key");

    let since =
        |listed: usize| given_since(&database, (head, listed), &LedgerReclaimOwn::default());
    assert_eq!(since(10), LedgerReclaimSince::default());
    // A start, and what it says of itself.
    let mut start = more(&database, head + 1);
    let owner = start.owner();
    start.observed(owner, NOW_MS);
    start.start(NOW_MS);
    start.measured(owner);
    recorded(&mut start, "config.fixture");
    recorded(&mut start, "host.storage_fixture");
    start.append();
    let own = since(10);
    assert_eq!((own.records, own.not_to_be_lost), (5, 0), "{own:?}");
    assert!(own.refusal().is_none());
    let types = [
        ("performance.summary", 1),
        ("runtime.fact_recorded", 2),
        ("runtime.lifecycle_observed", 1),
        ("runtime.started", 1),
    ];
    assert_eq!(
        own.types,
        BTreeMap::from(types.map(|(name, records)| (name.to_owned(), records)))
    );

    // A command, a fact of an account, and a fact of the Runtime that is none of a start's.
    let mut others = more(&database, head + 6);
    let command = others.neutral(NOW_MS);
    let published = others.published("fixture_since");
    let mark = recorded(&mut others, "host.fixture");
    others.append();
    let loss = |sequence: u64, event_type: &str, fact_key: Option<&str>| LedgerReclaimLoss {
        sequence,
        event_type: event_type.to_owned(),
        fact_key: fact_key.map(str::to_owned),
        phase: None,
        signal_id: None,
        run_id: None,
    };
    let all = [
        loss(command, "command.received", None),
        loss(published, "fact.published", Some("resource.fixture_since")),
        loss(mark, "runtime.fact_recorded", Some("host.fixture")),
    ];
    let lost = since(10);
    assert_eq!((lost.records, lost.not_to_be_lost), (8, 3), "{lost:?}");
    assert_eq!(lost.first, all);
    // Fewer are listed, and all are counted.
    let lost = since(2);
    assert_eq!((lost.not_to_be_lost, lost.first.as_slice()), (3, &all[..2]));
    let refusal = lost.refusal().expect("they would be lost");
    assert_eq!(
        (refusal.code(), refusal.operation()),
        ("ledger_reclaim_undo_refused", "ledger_reclaim_undo")
    );
    let outcome = refusal.outcome_values().expect("how many, and the first");
    for (name, value) in [("count", 3), ("ledger_sequence", command)] {
        assert_eq!(outcome.value(name), Some(&serde_json::json!(value)));
    }

    let stopped = LedgerReclaimWatch::new(|_| true);
    let own = LedgerReclaimOwn::default();
    assert_eq!(
        super::super::super::since(&database, (head, 10), &own, &stopped).expect("an answer"),
        None
    );
}

/// What `database` was given after a record of it, where nobody stops the reading.
fn given_since(
    database: &RuntimeDatabase,
    asked: (u64, usize),
    own: &LedgerReclaimOwn<'_>,
) -> LedgerReclaimSince {
    let watch = LedgerReclaimWatch::new(|_| false);
    super::super::super::since(database, asked, own, &watch)
        .expect("every record reads")
        .expect("nobody stopped it")
}

/// An observation of an instance's facts `keys`, all from `source`.
fn observed_facts(book: &mut Book, keys: &[&str], source: &str) -> u64 {
    observed_in(book, keys, (source, "fixture-snapshot"))
}

/// The same in the snapshot `snapshot`.
fn observed_in(book: &mut Book, keys: &[&str], (source, snapshot): (&str, &str)) -> u64 {
    let records = keys
        .iter()
        .map(|key| FactRecord {
            scope: FactScope::Instance {
                instance_id: "fixture-instance-a".to_owned(),
            },
            key: (*key).to_owned(),
            content: FactContent::Inline {
                value: FactValue::Boolean(true),
            },
            observed_at_unix_ms: NOW_MS,
            expires_at_unix_ms: None,
            ttl_policy: None,
            confidence_milli: 1_000,
            source_detector: source.to_owned(),
            source_snapshot_id: snapshot.to_owned(),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: "5".repeat(64),
            invalidate_on: Vec::new(),
        })
        .collect();
    let observation = FactObservation { records };
    let payload = FactPayloadDraft::observation(observation, Vec::new(), AuditInput::new())
        .expect("an observation");
    book.push(NOW_MS, runtime(), payload.into())
}

/// The planning signal `id` of a goal that was missed, as the policy records one.
fn signalled(book: &mut Book, id: &str, outcome: Outcome) -> u64 {
    let signal = PolicyPayloadDraft::planning_signal_observed(
        PolicyPlanningSignalEventData {
            signal_id: id.to_owned(),
            instance_id: "fixture-instance-a".to_owned(),
            task_id: Some("fixture-task".to_owned()),
            kind: PolicyPlanningSignalKind::GoalMissed,
            outcome,
            observed_at_unix_ms: NOW_MS,
            detection_budget: None,
        },
        AuditInput::new(),
    );
    let policy = EventOrigin::new(
        EventSource::Scheduler,
        OriginModule::Policy,
        EventActor::Scheduler,
    );
    book.push(NOW_MS, policy, signal.into())
}

/// A due slot that the gate `gate` held back.
fn held_back_by(gate: &'static str) -> Outcome {
    Outcome::relayed("clock_slot_deferred")
        .task_id("fixture-task")
        .alias("fixture-instance-a")
        .gate_code(Code::relayed(gate).expect("a registered code"))
        .occurrence_unix_ms(NOW_MS)
}

/// A failure the writer `origin` records, which did `effect`, of `run` when it has one.
fn failure_of(
    book: &mut Book,
    origin: EventOrigin,
    effect: EffectDisposition,
    of_a_run: bool,
) -> u64 {
    let detail = DiagnosticDetailDraft::new(
        "fixture_category",
        LedgerLocation::AppendEvent.location(),
        "fixture_backend",
        "fixture_operation",
    );
    let payload = RuntimePayloadDraft::failed(
        DiagnosticCode::RuntimeDiagnostic,
        effect,
        Outcome::relayed("capture_failed"),
        detail,
        AuditInput::new(),
    );
    let links = if of_a_run {
        EventLinksDraft::default().with_run_id(book.ids.mint_run_id().expect("a run id"))
    } else {
        EventLinksDraft::default()
    };
    book.linked(NOW_MS, origin, links, payload.into())
}

#[test]
fn r5_k_what_the_next_start_writes_again_may_be_lost_and_nothing_beside_it() {
    const PAUSED: &str = "host.fixture_pauses";
    const UNSET: &str = "host.fixture_unset";
    const OWN: [&str; 2] = ["session.fixture.available", "session.fixture.tasks"];
    const BOOK: &str = "session.fixture.book";
    const BOOK_WRITER: &str = "runtime.fixture-book";
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    let head = written.built.head_sequence;
    let root = written.as_root(&fixture);
    let database = Arc::new(opened(&root));

    // A pause as it was set, and the start that recorded it, which a later one names anew.
    let pause = |scope: &str, since: u64, start: &str| {
        BTreeMap::from([
            ("scope".to_owned(), FactScalar::String(scope.to_owned())),
            ("since".to_owned(), FactScalar::TimestampMs(since)),
            ("start".to_owned(), FactScalar::String(start.to_owned())),
        ])
    };
    let all = |since: u64, start: &str| {
        FactValue::RecordList(vec![pause("all", since, start), pause("one", 2, start)])
    };
    let restated = [
        LedgerReclaimRestated {
            key: PAUSED,
            value: Some(all(1, "the first")),
            of_the_start: &["start"],
        },
        LedgerReclaimRestated {
            key: UNSET,
            value: None,
            of_the_start: &[],
        },
    ];
    // What a start publishes of its instances, and the book it closes, which is written for other things
    // too; and the signals that are found again, of one kind only those a pause gave rise to.
    let published = [
        LedgerReclaimPublished {
            keys: &OWN,
            sources: &["runtime.fixture"],
            snapshot_begins: "",
        },
        LedgerReclaimPublished {
            keys: &[BOOK],
            sources: &[BOOK_WRITER],
            snapshot_begins: "fixture_book:restart:start-",
        },
    ];
    let signals = [
        LedgerReclaimSignals {
            id_begins: "signal:fixture:ended:",
            gates: &[],
        },
        LedgerReclaimSignals {
            id_begins: "signal:fixture:deferred:",
            gates: &["dispatch_paused_global", "dispatch_paused_instance"],
        },
    ];
    let own = LedgerReclaimOwn {
        restated: &restated,
        published: &published,
        signals: &signals,
    };
    let missed = || Outcome::new(SharedCode::MaxStepsReached);

    let mut same = more(&database, head + 1);
    for key in [
        "provider.adb_gate",
        "host.storage",
        "host.contained_settlement",
        "host.idle_state",
        "host.capped_episodes",
    ] {
        recorded(&mut same, key);
    }
    recorded_as(&mut same, PAUSED, all(1, "the second"));
    recorded_as(&mut same, PAUSED, all(1, "the third"));
    observed_facts(&mut same, &OWN, "runtime.fixture");
    failure_of(&mut same, runtime(), EffectDisposition::NotPerformed, false);
    let closed = (BOOK_WRITER, "fixture_book:restart:start-1");
    observed_in(&mut same, &[BOOK], closed);
    signalled(&mut same, "signal:fixture:ended:1", missed());
    for (gate, id) in [
        ("dispatch_paused_global", "signal:fixture:deferred:1"),
        ("dispatch_paused_instance", "signal:fixture:deferred:2"),
    ] {
        signalled(&mut same, id, held_back_by(gate));
    }
    // An emulator under a name it did not have before: a start asks for a person's word again.
    let renamed = RuntimePayloadDraft::instance_bound(
        "fixture-instance-a",
        ExecutionBackendProvenance::PhysicalDevice,
        None,
        None,
        false,
        InstanceBindingSource::Discovered,
        Some(3),
        Some("neutral-two".to_owned()),
        None,
        None,
        AuditInput::new(),
    );
    same.push(NOW_MS, runtime(), renamed.into());
    same.append();
    let may = given_since(&database, (head, 10), &own);
    assert_eq!((may.records, may.not_to_be_lost), (14, 0), "{may:?}");

    // Each with one thing another: a pause that was set anew, one that was lifted, one more, one in the
    // place of another, one the other database knows nothing of, and one that was dropped whole; a mark
    // and a wake; another source of a fact, and a fact beside the Runtime's own; a book closed for a
    // person who took the instance over, one a run booked on, and one from another source; a failure that
    // did something, one that may have, one of a run and one of another writer; and what the ledger says of
    // a writer that was not closed.
    let mut others = more(&database, head + 15);
    let paused = [
        all(9, "the fourth"),
        FactValue::RecordList(vec![pause("all", 1, "the fourth")]),
        FactValue::RecordList(vec![
            pause("all", 1, "the fourth"),
            pause("one", 2, "the fourth"),
            pause("two", 3, "the fourth"),
        ]),
        FactValue::RecordList(vec![
            pause("one", 2, "the fourth"),
            pause("all", 1, "the fourth"),
        ]),
        FactValue::RecordList(Vec::new()),
    ]
    .map(|value| recorded_as(&mut others, PAUSED, value));
    let mut kept = paused.to_vec();
    kept.push(recorded(&mut others, UNSET));
    for key in ["host.ledger_holds", "host.agent_wake"] {
        kept.push(recorded(&mut others, key));
    }
    kept.push(observed_facts(&mut others, &OWN[..1], "detector.fixture"));
    kept.push(observed_facts(
        &mut others,
        &[OWN[0], "session.other"],
        "runtime.fixture",
    ));
    for named in [
        (BOOK_WRITER, "fixture_book:takeover:req-1"),
        (BOOK_WRITER, "fixture_book:booked:run-1"),
        ("runtime.fixture", "fixture_book:restart:start-1"),
    ] {
        kept.push(observed_in(&mut others, &[BOOK], named));
    }
    let scheduler = EventOrigin::new(
        EventSource::Scheduler,
        OriginModule::Scheduler,
        EventActor::Scheduler,
    );
    for (origin, effect, of_a_run) in [
        (runtime(), EffectDisposition::Performed, false),
        (runtime(), EffectDisposition::Indeterminate, false),
        (runtime(), EffectDisposition::NotPerformed, true),
        (scheduler, EffectDisposition::NotPerformed, false),
    ] {
        kept.push(failure_of(&mut others, origin, effect, of_a_run));
    }
    let system = EventOrigin::new(
        EventSource::System,
        OriginModule::GlobalLedger,
        EventActor::System,
    );
    let not_closed =
        LedgerPayloadDraft::recovered(RecoveryReason::StaleOwner, None, 0, AuditInput::new());
    kept.push(others.push(NOW_MS, system, not_closed.into()));
    // And the three ways a start under a pause is left without a way back: the recovery ladder climbed,
    // the policy took down a signal that counts later (of another kind, and of a slot something else than
    // a pause held back), and somebody asked for something.
    let owner = others.owner();
    let climbed = RuntimePayloadDraft::lifecycle_observed(
        owner,
        RuntimeLifecyclePhase::RecoveryLadderFinished {
            ladder_result: RecoveryLadderOutcome::Recovered,
            rungs_tried: 1,
            outcome: None,
        },
        AuditInput::new(),
    );
    kept.push(others.push(NOW_MS, runtime(), climbed.into()));
    let signals_kept = [
        ("signal:fixture:stopped:1", missed()),
        (
            "signal:fixture:deferred:3",
            held_back_by("dispatch_resource_fenced"),
        ),
        ("signal:fixture:deferred:4", missed()),
    ]
    .map(|(id, outcome)| {
        kept.push(signalled(&mut others, id, outcome));
        id
    });
    kept.push(others.neutral(NOW_MS));
    others.append();
    let since = given_since(&database, (head, 100), &own);
    assert_eq!(
        since
            .first
            .iter()
            .filter_map(|loss| loss.signal_id.as_deref())
            .collect::<Vec<_>>(),
        signals_kept,
        "each is told by its id"
    );
    assert_eq!(
        since
            .first
            .iter()
            .map(|loss| loss.sequence)
            .collect::<Vec<_>>(),
        kept,
        "{since:?}"
    );
    assert_eq!(since.not_to_be_lost, kept.len() as u64);
    // Who does not say what a start writes of its own is told of every pause, of its facts, its book and its
    // signals too.
    let untold = given_since(&database, (head, 100), &LedgerReclaimOwn::default());
    assert_eq!(untold.not_to_be_lost, since.not_to_be_lost + 7);
}

#[test]
fn r5_j_what_goes_with_a_record_is_held_against_its_own_bytes() {
    let Runs {
        fixture,
        done,
        naming,
        ..
    } = runs_as_written();
    let written = written(&fixture, fixture.plan());
    let entry = entries_of(&raw(&fixture.root.path().join(DATABASE_FILE)), &done)[0];
    let wanted = [naming, entry];
    assert!(
        wanted
            .iter()
            .all(|sequence| written.plan.removes(*sequence) && segment_of(*sequence) == 0),
        "{wanted:?}"
    );
    let [of_naming, of_entry] =
        wanted.map(|sequence| format!("WHERE sequence={}", encode(sequence)));
    // Done to the old database where it lay, with what has it as it was. None of it is in a hash.
    let longer = |table: &str, column: &str, of: &str| {
        (
            format!("UPDATE {table} SET {column}={column}||'0' {of}"),
            format!("UPDATE {table} SET {column}=substr({column},1,length({column})-1) {of}"),
        )
    };
    let relations = ("ledger_index_mismatch", "verify_sqlite_relations");
    let frame_index = ("ledger_index_mismatch", "verify_ledger_frame_refs");
    let at = encode(entry);
    for (what, (damage, repair), refusal, differs) in [
        (
            "a column",
            (
                format!(
                    "UPDATE ledger_events SET timestamp_unix_ms=timestamp_unix_ms+1 {of_entry}"
                ),
                format!(
                    "UPDATE ledger_events SET timestamp_unix_ms=timestamp_unix_ms-1 {of_entry}"
                ),
            ),
            ("ledger_record_mismatch", "verify_sqlite_record"),
            entry,
        ),
        (
            "a link",
            longer("ledger_links", "instance_id", &of_entry),
            relations,
            entry,
        ),
        (
            "an artifact it has not",
            (
                format!(
                    "INSERT INTO ledger_artifacts(sequence,ordinal,artifact_id,kind,run_id,frame_id,correlation_id,object_key,media_type,byte_count,sha256,created_at_unix_ms,producer,retention_class,redaction_state) VALUES({at},0,'{}','capture.frame','{done}',NULL,NULL,'fixture','fixture',{},'fixture',{},'fixture','fixture','fixture')",
                    artifact_text(9),
                    encode(1),
                    encode(AT_MS)
                ),
                format!("DELETE FROM ledger_artifacts {of_entry}"),
            ),
            relations,
            entry,
        ),
        (
            "its row of the frame index",
            longer("ledger_frame_refs", "target_id", &of_naming),
            frame_index,
            naming,
        ),
        (
            "a row of the frame index it has not",
            (
                format!(
                    "INSERT INTO ledger_frame_refs(target_kind,target_id,sequence,pointer,run_id) VALUES('run','{done}',{at},'read_confirmed',NULL)"
                ),
                format!("DELETE FROM ledger_frame_refs {of_entry}"),
            ),
            frame_index,
            entry,
        ),
    ] {
        change(&fixture, &damage);
        let root = written.as_root(&fixture);
        {
            let database = opened(&root);
            let refused = written_back(&database, &fixture.database, &of_sequences(&wanted))
                .expect_err("it is not what the record says");
            assert_eq!(
                (refused.code(), refused.operation()),
                refusal,
                "{what}: {refused}"
            );
            let told = refused.detail().expect("which one it is");
            assert!(
                told.contains(&format!("sequence={differs}; segment=0 ")),
                "{what}: {told}"
            );
        }
        let there = stored_sequences(&raw(&root.path().join(DATABASE_FILE)), "ledger_events");
        assert!(
            wanted.iter().all(|sequence| !there.contains(sequence)),
            "{what}: nothing of the segment stays"
        );
        assert_eq!(generation(&root), 1, "{what}");
        change(&fixture, &repair);
    }

    let root = written.as_root(&fixture);
    let restored = written_back(&opened(&root), &fixture.database, &of_sequences(&wanted))
        .expect("as it was it is written back");
    assert_eq!(restored.restored.records, 2);
}

#[test]
fn r5_h_another_count_of_the_old_ledger_ends_the_writing_before_its_other_tables() {
    let fixture = as_written();
    let plan = fixture.plan();
    change(
        &fixture,
        "UPDATE ledger_usage_tally SET bytes=bytes+1 WHERE segment=2 AND event_type='command.received'",
    );
    let folder = tempfile::tempdir().expect("an empty folder");
    let inputs = with(&fixture, named_plan(plan), folder.path());
    let watch = LedgerReclaimWatch::new(|_| false);
    let refused = super::super::super::build(&fixture.database, &inputs, &watch, |_| {})
        .expect_err("its own count of a segment is another");
    assert_eq!(
        (refused.code(), refused.operation()),
        ("ledger_reclaim_build_mismatch", "ledger_reclaim_build"),
        "{refused}"
    );
    assert_eq!(
        refused
            .outcome_values()
            .and_then(|outcome| outcome.value("name")),
        Some(&serde_json::json!("usage_accounted"))
    );
    let told = refused.detail().expect("what differs");
    assert!(
        told.starts_with("usage_accounted: counted_before segment=2 "),
        "{told}"
    );
    let passes = watch
        .steps()
        .iter()
        .map(|step| step.pass)
        .collect::<Vec<_>>();
    assert!(
        passes.contains(&LedgerReclaimPass::Copy) && !passes.contains(&LedgerReclaimPass::Tables),
        "{passes:?}"
    );
    let format =
        raw(&folder.path().join(DATABASE_FILE))
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
    assert_ne!(format, Ok(3));
}

#[test]
fn r5_i_every_statement_of_the_writing_back_passes_the_plan_rule() {
    for sql in super::super::super::restore::STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        assert!(
            !check.plan.iter().any(|step| step.contains("TEMP B-TREE")),
            "nothing is sorted: {sql}: {check:?}"
        );
    }
}
