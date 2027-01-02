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
//   listed with its type and its key, as many as were asked for.
// - (h) A count of the old ledger that is another ends the writing of a new one before its other tables.
// - (i) Every statement passes the plan rule.
//
// The ledgers are those of `gate_285_r4`. A segment is 64 records here. No clock, no sleep.

use super::*;
use crate::global::sqlite::reclaimed::read_bits;
use crate::global::sqlite::usage_tally::segment_of;
use actingcommand_contract::{RunId, RuntimeFactRecord, RuntimeFactScope};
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
    let record = RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: key.to_owned(),
        value: FactValue::Integer(1),
        observed_at_unix_ms: NOW_MS,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let payload = RuntimePayloadDraft::fact_recorded(record, AuditInput::new());
    book.push(NOW_MS, runtime(), payload.into())
}

#[test]
fn r5_a_what_is_named_is_written_back_as_it_was_and_told_as_there() {
    use LedgerReclaimCheck as Check;
    let fixture = sample();
    // A step that names a file nobody stored: a row of the frame index that goes with it.
    let naming = goes_of(&fixture.plan())[2];
    change(
        &fixture,
        &format!(
            "INSERT INTO ledger_frame_refs(target_kind,target_id,sequence,pointer,run_id) VALUES('artifact','{}',{},'published_artifact',NULL)",
            artifact_text(9),
            encode(naming)
        ),
    );
    let written = written(&fixture, fixture.plan());
    let plan = &written.plan;
    let goes = goes_of(plan);
    assert_eq!(goes[2], naming, "it goes all the same: {plan:?}");
    let old = raw(&fixture.root.path().join(DATABASE_FILE));
    let of_done = stored_sequences(
        &old,
        &format!(
            "ledger_events WHERE event_type='{STEP}' AND sequence IN (SELECT sequence FROM ledger_links WHERE run_id='{DONE_RUN}')"
        ),
    );

    // By its sequence that step, one of the two steps of a run, and a record that never went; a run
    // whole; and the looks of the first segment.
    let named = [naming, of_done[0], goes[0] + 1];
    let runs = [identifier::<RunId>(FAILED_RUN).expect("a run id")];
    let kinds = [LedgerReclaimStretch {
        event_type: EventType::RecognitionCompleted,
        from_sequence: 1,
        to_sequence: 64,
    }];
    let mut wanted = BTreeSet::from(named);
    wanted.extend(stored_sequences(
        &old,
        &format!("ledger_links WHERE run_id='{FAILED_RUN}'"),
    ));
    wanted.extend(
        stored_sequences(&old, &format!("ledger_events WHERE event_type='{LOOK}'"))
            .into_iter()
            .filter(|sequence| *sequence <= 64),
    );
    let (back, there) = wanted
        .into_iter()
        .partition::<Vec<u64>, _>(|sequence| plan.removes(*sequence));
    assert!(back.len() > 20 && there.len() > 1, "{back:?} {there:?}");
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
    let row = |class: &str, at: u64| (DONE_RUN.to_owned(), class.to_owned(), 1_i64, encode(at));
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
    let fixture = sample();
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
    let other = sample();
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
    let fixture = sample();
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
    let fixture = sample();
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
    let fixture = sample();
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
    let lost = ["ledger_artifacts", "ledger_links", "ledger_events"]
        .map(|table| format!("DELETE FROM {table} WHERE sequence={}", encode(goes[0] + 1)))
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

    let since = |listed: usize| {
        let watch = LedgerReclaimWatch::new(|_| false);
        super::super::super::since(&database, head, listed, &watch)
            .expect("every record reads")
            .expect("nobody stopped it")
    };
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
        run_id: None,
    };
    let all = [
        loss(command, "command.received", None),
        loss(published, "fact.published", None),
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
    assert_eq!(
        super::super::super::since(&database, head, 10, &stopped).expect("an answer"),
        None
    );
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
