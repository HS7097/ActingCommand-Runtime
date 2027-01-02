// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R4 (`contracts/ledger-maintenance.md`, "A database without the reclaimed records"): a
// database written anew from a ledger without the records of a plan, and its comparison with it.
// - (a) It has every record but the plan's, told as reclaimed, passes every check, and not one byte of
//   the old database or its log changed.
// - (b) It opens as a Runtime's writer opens it, and is written on.
// - (c) Only less than the plan goes: what came after it, what a new mark holds and what the plan
//   itself kept for a reason that is gone stays.
// - (d) Stopped in any of its passes it leaves nothing that is a ledger, or nothing that passes.
// - (e) Each check finds the one thing done to a sound database that it is there for.
// - (f) A plan of another ledger, one changed since it was written and one of other rules are refused
//   before a file is made; a record that stays and is damaged ends the writing.
// - (g) What goes now is told before a file is made, with the start line and its four places, and where
//   it is too little of the plan, or nothing at all, none is made.
// - (h) The usage tally of the new database has of every segment what is there and what went, also where
//   the old one had counted nothing or not all, and a count that is another is found.
// - (i) A check that is not passed names the file and both answers, the run, and the types.
// - (j) The time of each pass is told once, and a watch beside another has passes of its own.
// - (k13) The performance summaries before the start line that the open of a start reads on its way back
//   to the owners it needs stay, whatever `ledger_observer.history_page_rows` it runs under, and with
//   what those opens read the new database passes, which has them; older ones go all the same.
//
// The ledgers are laid out as `gate_285_r1` does, whose columns are set by hand: the writing looks at
// each record's bytes, hash, tag and predecessor, which that leaves as they were. Those of (b), (h) and
// (k13) are made of records as they are written alone. A segment is 64 records here. No clock, no sleep.

use super::*;
use crate::global::history::DEFAULT_HISTORY_PAGE_ROWS;
use crate::global::{LedgerFailurePlan, LedgerOpenTiming, LedgerWritePolicy};
use actingcommand_runtime_database::{DATABASE_FILE, INTEGRITY_KEY_FILE, RebuildSettings};
use std::path::Path;

/// When the records were reclaimed.
const WRITTEN_MS: u64 = NOW_MS + 1;
// The runs of the sample, whose ids the frame cleaner's answers decode: one that succeeded, one that
// failed, one whose frame is in the live store, and one whose frame was kept.
const DONE_RUN: &str = "run_000000000000000000000000000000d1";
const FAILED_RUN: &str = "run_000000000000000000000000000000d2";
const LIVE_RUN: &str = "run_000000000000000000000000000000d3";
const KEPT_RUN: &str = "run_000000000000000000000000000000d4";
const CORRELATION: &str = "correlation_000000000000000000000000000000c1";
/// Takes the frames' pins from them.
const UNPIN: &str = "UPDATE ledger_links SET frame_id=NULL WHERE sequence IN (SELECT sequence FROM ledger_events WHERE event_type='artifact.pin_recorded')";

/// A frame of `run` as the file `number`: captured, verified and pinned.
fn framed_run(book: &mut Book, number: u8, run: &str) {
    let frame = format!("frame_{number:032x}");
    let records = [CAPTURE, "artifact.verified", "artifact.pin_recorded"]
        .map(|kind| book.row(kind, Some(run)));
    for sequence in records {
        book.sql.push(format!(
            "UPDATE ledger_links SET frame_id='{frame}' WHERE sequence={}",
            encode(sequence)
        ));
    }
    file(
        book,
        records[1],
        number,
        ("capture.frame", run),
        &format!("'{frame}'"),
    );
    book.ends(run, "completed", None);
}

/// The record `sequence` stored the file `number` of `kind`, of `run`.
fn file(book: &mut Book, sequence: u64, number: u8, (kind, run): (&str, &str), frame: &str) {
    book.sql.push(format!(
        "INSERT INTO ledger_artifacts(sequence,ordinal,artifact_id,kind,run_id,frame_id,correlation_id,object_key,media_type,byte_count,sha256,created_at_unix_ms,producer,retention_class,redaction_state) VALUES({},0,'{}','{kind}','{run}',{frame},NULL,'fixture','fixture',{},'fixture',{},'fixture','fixture','fixture')",
        encode(sequence),
        artifact_text(number),
        encode(1),
        encode(AT_MS)
    ));
}

/// A ledger of four segments with something of everything a check looks at.
fn sample() -> Fixture {
    let mut book = Book::new();
    for _ in 0..50 {
        book.row(STEP, None);
        book.neutral(AT_MS);
        book.row(LOOK, None);
    }
    // At Warning, and named by the index table.
    let warning = book.row(LOOK, None);
    book.set(warning, "severity", "warning");
    let named = book.row(STEP, None);
    book.sql.push(format!(
        "INSERT INTO ledger_index(role,key,sequence,event_id,value_sha256) SELECT 'state','fixture/named',sequence,event_id,record_sha256 FROM ledger_events WHERE sequence={}",
        encode(named)
    ));
    for kind in [STEP, LOOK, STEP] {
        book.row(kind, Some(DONE_RUN));
    }
    book.ends(DONE_RUN, "completed", None);
    for kind in [STEP, CAPTURE, CAPTURE] {
        book.row(kind, Some(FAILED_RUN));
    }
    book.ends(FAILED_RUN, "failed", Some("capture_failed"));
    framed_run(&mut book, 1, LIVE_RUN);
    framed_run(&mut book, 2, KEPT_RUN);
    let document = book.row("artifact.verified", Some(KEPT_RUN));
    file(
        &mut book,
        document,
        3,
        ("diagnostic.json", KEPT_RUN),
        "NULL",
    );
    let mut fixture = book.finish();
    fixture.inputs.files = LedgerReclaimFiles {
        live_frames: BTreeSet::from([artifact(1)]),
        kept_frames: BTreeSet::from([artifact(2)]),
        live_documents: BTreeSet::from([artifact(3)]),
        ..LedgerReclaimFiles::default()
    };
    fixture
}

/// A ledger of records as they are written, whose columns nobody set: those of a start long gone, and the
/// starts of the two latest owners, of which everything stays. Of the first one's records the replaced
/// publications go; its summaries stay, since the open of a start reads back over all of so short a
/// ledger.
fn as_written() -> Fixture {
    let mut book = Book::new();
    let owner = book.owner();
    book.measured(owner);
    book.start(AT_MS);
    for _ in 0..50 {
        book.measured(owner);
        book.published("fixture_level");
        book.neutral(AT_MS);
    }
    let owner = book.owner();
    book.observed(owner, AT_MS);
    book.start(AT_MS);
    let line = book.starts_again();
    book.append();
    book.closed(line)
}

/// A ledger of records as they are written whose last starts lie far apart.
struct FarApart {
    fixture: Fixture,
    /// Summaries of an owner long gone, from long before the start line.
    older: Vec<u64>,
    /// More of them, the last records before the start line.
    read_back: Vec<u64>,
}

fn starts_far_apart() -> FarApart {
    // How long the epoch is that an open reads back whole.
    const EPOCH: usize = 300;
    let mut book = Book::new();
    let gone = book.owner();
    book.measured(gone);
    book.start(AT_MS);
    let older = [(); 3].map(|()| book.measured(gone)).to_vec();
    // Farther than any page's rows take an open back before that epoch.
    book.quiet(MAX_HISTORY_PAGE_ROWS + 2 * EPOCH);
    let read_back = (0..40).map(|_| book.measured(gone)).collect();
    let long = book.owner();
    let line = book.measured(long);
    book.start(AT_MS);
    book.quiet(EPOCH);
    let end = book.measured(long);
    // The start after it closed what it left, so the next one needs it too: its open reads back from the
    // start of this owner over that epoch, in chunks that double, and past its first record.
    let closing = book.owner();
    book.observed(closing, AT_MS);
    book.imported(closing, long, end);
    book.start(AT_MS);
    book.starts_again();
    book.append();
    FarApart {
        fixture: book.closed(line),
        older,
        read_back,
    }
}

/// What the opens of starts read of the ledger of `fixture`, as `ledger_observer.start_read_log_path`
/// tells it, one with pages of each of `page_rows`. Each authenticates the newest record alone: the whole
/// of so short a ledger would be its tail otherwise.
fn read_by_opens(fixture: &Fixture, page_rows: &[usize]) -> Bits {
    let root = fixture.root.path();
    fixture.database.keep_read_rows();
    for rows in page_rows {
        let policy = LedgerWritePolicy::new(1, vec![0], 120_000, 1_000, 1 << 30);
        let plan = LedgerFailurePlan::new(
            policy.expect("the write policy"),
            &root.canonicalize().expect("the root's path"),
            None,
            *IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_owner_epoch()
                .expect("owner epoch")
                .transport(),
            NOW_MS,
        )
        .with_open_verify_tail_records(1)
        .with_history_page_rows(*rows);
        let limits = MaintenanceLimits::default();
        let deadline = limits.deadline().expect("deadline");
        LedgerMaintenance::acquire(root, false, limits, deadline)
            .expect("the maintenance owner")
            .open_writer_timed(
                Arc::clone(&fixture.database),
                OWNER.into(),
                Some(plan),
                &mut LedgerOpenTiming::default(),
            )
            .expect("the open of a start")
            .close()
            .expect("close the writer");
    }
    let read = fixture.database.read_rows();
    Bits(read.expect("the rows read are kept"))
}

fn with(
    fixture: &Fixture,
    (plan, plan_sha256): (LedgerReclaimPlan, String),
    folder: &Path,
) -> LedgerReclaimBuildInputs {
    LedgerReclaimBuildInputs {
        plan,
        plan_sha256,
        now: fixture.inputs.clone(),
        max_spared_percent: 10,
        folder: folder.to_path_buf(),
        settings: RebuildSettings {
            temp_dir: std::env::temp_dir(),
            cache_bytes: 1 << 20,
            sort_threads: 2,
        },
        approval: LedgerReclaimApproval {
            approved_by: Some("fixture".to_owned()),
            approved_at_unix_ms: Some(NOW_MS),
        },
        at_unix_ms: WRITTEN_MS,
    }
}

/// A mark on the record `sequence` alone.
fn hold(sequence: u64) -> LedgerReclaimHold {
    LedgerReclaimHold {
        name: Some("fixture".to_owned()),
        held: LedgerHeld::Range {
            instance_id: None,
            from_sequence: sequence,
            to_sequence: sequence,
            from_unix_ms: 1,
            to_unix_ms: 0,
        },
    }
}

/// Changes the old database.
fn change(fixture: &Fixture, sql: &str) {
    fixture
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute_batch(sql)
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// The first thing `check` found; it is not passed.
fn found(comparison: &LedgerReclaimComparison, check: LedgerReclaimCheck) -> String {
    let result = comparison
        .checks
        .iter()
        .find(|result| result.check == check)
        .unwrap_or_else(|| panic!("{check:?} was not made: {comparison:?}"));
    assert!(!result.passed, "{comparison:?}");
    result.found.clone().expect("what differs")
}

/// A plan with the digest it is written under.
fn named_plan(plan: LedgerReclaimPlan) -> (LedgerReclaimPlan, String) {
    let sha256 = digest(&serde_json::to_vec(&plan).expect("the plan alone"));
    (plan, sha256)
}

/// A database written anew, and by which plan.
struct Written {
    folder: TempDir,
    plan: LedgerReclaimPlan,
    plan_sha256: String,
    built: LedgerReclaimBuilt,
}

fn written(fixture: &Fixture, plan: LedgerReclaimPlan) -> Written {
    let folder = tempfile::tempdir().expect("an empty folder");
    let inputs = with(fixture, named_plan(plan), folder.path());
    let watch = LedgerReclaimWatch::new(|_| false);
    let built = super::super::build(&fixture.database, &inputs, &watch, |_| {})
        .expect("a new database")
        .expect("nobody stopped it");
    Written {
        folder,
        plan: inputs.plan,
        plan_sha256: inputs.plan_sha256,
        built,
    }
}

/// What the Runtime's own state says of the fixture, and of a database written from it.
fn side(fixture: &Fixture) -> LedgerReclaimSide {
    LedgerReclaimSide {
        starts: fixture.inputs.starts,
        projection_sequences: fixture.inputs.projection_sequences.clone(),
    }
}

impl Written {
    /// Compares the database in `folder` with the fixture's.
    fn compared(
        &self,
        fixture: &Fixture,
        folder: &Path,
        built: &LedgerReclaimSide,
        start_reads: Option<&[u8]>,
    ) -> LedgerReclaimComparison {
        let database = Arc::new(
            fixture
                .database
                .open_rebuilt(folder, DatabaseLocation::OpenExistingDatabase.location())
                .expect("the new database"),
        );
        let inputs = LedgerReclaimCompareInputs {
            plan: &self.plan,
            plan_sha256: &self.plan_sha256,
            files: &fixture.inputs.files,
            source: &side(fixture),
            built,
            written: Some(&self.built),
            start_reads,
        };
        let watch = LedgerReclaimWatch::new(|_| false);
        super::super::compare(&fixture.database, &database, inputs, &watch)
            .expect("a comparison")
            .expect("nobody stopped it")
    }

    /// A copy of the new database after `sql`.
    fn after(&self, sql: &str) -> TempDir {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join(DATABASE_FILE);
        std::fs::copy(self.folder.path().join(DATABASE_FILE), &path).expect("a copy");
        raw(&path)
            .execute_batch(&format!("PRAGMA foreign_keys=OFF; {sql}"))
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        folder
    }

    /// The new database as a state root of its own, with the key.
    fn as_root(&self, fixture: &Fixture) -> TempDir {
        let root = tempfile::tempdir().expect("a state root");
        for (from, name) in [
            (self.folder.path(), DATABASE_FILE),
            (fixture.root.path(), INTEGRITY_KEY_FILE),
        ] {
            std::fs::copy(from.join(name), root.path().join(name)).expect("a file of the root");
        }
        root
    }
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).expect("the file of a database")
}

fn number(connection: &Connection, sql: &str) -> i64 {
    connection
        .query_row(sql, [], |row| row.get(0))
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

fn stored_sequences(connection: &Connection, table: &str) -> Vec<u64> {
    connection
        .prepare(&format!(
            "SELECT DISTINCT sequence FROM {table} ORDER BY sequence"
        ))
        .expect("the records")
        .query_map([], |row| row.get::<_, i64>(0))
        .expect("the records")
        .map(|sequence| super::super::super::decode(sequence.expect("a record")))
        .collect()
}

fn failed(comparison: &LedgerReclaimComparison) -> Vec<LedgerReclaimCheck> {
    comparison
        .checks
        .iter()
        .filter(|check| !check.passed)
        .map(|check| check.check)
        .collect()
}

/// The bytes of a database and of its log.
fn bytes(root: &Path) -> [Option<Vec<u8>>; 2] {
    [DATABASE_FILE.to_owned(), format!("{DATABASE_FILE}-wal")]
        .map(|name| std::fs::read(root.join(name)).ok())
}

fn bits(sequences: impl IntoIterator<Item = u64>, head: u64) -> Vec<u8> {
    let mut bits = super::super::judge::Bits::through(head).expect("a small ledger");
    for sequence in sequences {
        bits.set(sequence);
    }
    bits.0
}

#[test]
fn r4_a_a_new_database_has_everything_but_the_plans_records_and_passes_every_check() {
    use LedgerReclaimCheck as Check;
    let fixture = sample();
    let plan = fixture.plan();
    assert!(
        plan.head_sequence > 128 && plan.remove.records > 100,
        "{plan:?}"
    );
    let before = bytes(fixture.root.path());
    let written = written(&fixture, plan);
    let (plan, built) = (&written.plan, &written.built);
    assert_eq!((built.removed, built.spared_records), (plan.remove, 0));
    assert_eq!(
        built.left.records + built.removed.records,
        plan.head_sequence
    );

    let (stays, goes) =
        (1..=plan.head_sequence).partition::<Vec<_>, _>(|sequence| !plan.removes(*sequence));
    let read = bits(stays.iter().copied(), plan.head_sequence);
    let comparison = written.compared(
        &fixture,
        written.folder.path(),
        &side(&fixture),
        Some(&read),
    );
    assert_eq!(
        comparison
            .checks
            .iter()
            .map(|check| (check.check, check.passed, check.found.clone()))
            .collect::<Vec<_>>(),
        [
            Check::SchemaSame,
            Check::HeadSame,
            Check::RecordsAccounted,
            Check::RecordsSame,
            Check::TablesSame,
            Check::ReclaimedTold,
            Check::UsageAccounted,
            Check::NamedPresent,
            Check::LatestPresent,
            Check::StartsSame,
            Check::StartReadsPresent,
            Check::FramesSame,
        ]
        .map(|check| (check, true, None::<String>))
    );
    assert!(comparison.passed() && comparison.refusal().is_none());
    assert_eq!(
        (comparison.left, comparison.removed),
        (built.left, built.removed)
    );
    assert!(before[0].is_some());
    assert!(
        bytes(fixture.root.path()) == before,
        "a byte of the old database or of its log changed"
    );

    // What the file itself says.
    let new = raw(&written.folder.path().join(DATABASE_FILE));
    for table in ["ledger_events", "ledger_links"] {
        assert_eq!(stored_sequences(&new, table), stays, "{table}");
    }
    assert_eq!(number(&new, "PRAGMA user_version"), 3);
    assert_eq!(number(&new, "PRAGMA auto_vacuum"), 2);
    assert_eq!(
        number(&new, "SELECT SUM(records) FROM ledger_reclaimed"),
        goes.len() as i64
    );
    let runs = new
        .prepare("SELECT run_id,class,state,records,at_unix_ms FROM ledger_reclaimed_runs ORDER BY run_id,class")
        .expect("the runs")
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .expect("the runs")
        .collect::<Result<Vec<_>, _>>()
        .expect("the runs");
    // Of the failed run its last frame stays, so its observations are done with one left.
    let row = |run: &str, class: &str, records| {
        (
            run.to_owned(),
            class.to_owned(),
            "done".to_owned(),
            records,
            encode(WRITTEN_MS),
        )
    };
    assert_eq!(
        runs,
        [
            row(DONE_RUN, "observations", 1),
            row(DONE_RUN, "steps", 2),
            row(FAILED_RUN, "observations", 1),
            row(FAILED_RUN, "steps", 1),
        ]
    );
    let state = new
        .query_row(
            "SELECT generation,facts_before_sequence,plan_sha256,approved_by,approved_at_unix_ms,source_head_sequence FROM ledger_reclaim_state",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            },
        )
        .expect("what the reclaiming goes by");
    assert_eq!(
        state,
        (
            1,
            // The plan's watermark itself: the last place whose facts can be restored.
            encode(plan.fact_watermark),
            written.plan_sha256.clone(),
            "fixture".to_owned(),
            encode(NOW_MS),
            encode(plan.head_sequence),
        )
    );
    assert!(!written.folder.path().join(INTEGRITY_KEY_FILE).exists());
}

#[test]
fn r4_b_a_runtimes_writer_opens_the_new_database_and_goes_on_in_it() {
    let fixture = as_written();
    let written = written(&fixture, fixture.plan());
    assert!(written.built.removed.records >= 49, "{:?}", written.built);
    let comparison = written.compared(&fixture, written.folder.path(), &side(&fixture), None);
    assert!(comparison.passed(), "{comparison:?}");

    let root = written.as_root(&fixture);
    let database = Arc::new(
        RuntimeDatabase::open_existing_for_start(root.path()).expect("a start's open of the file"),
    );
    let open = || {
        let limits = MaintenanceLimits::default();
        let deadline = limits.deadline().expect("deadline");
        LedgerMaintenance::acquire(root.path(), true, limits, deadline)
            .expect("maintenance owner")
            .open_writer(Arc::clone(&database), OWNER.into())
            .expect("a writer over reclaimed records")
            .close()
            .expect("close the writer");
    };
    open();
    let head = written.built.head_sequence;
    let mut more = Book {
        database: Arc::clone(&database),
        root: tempfile::tempdir().expect("a folder"),
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        fingerprinter: Sha256SecretFingerprinter::new(STATE_KEY).expect("fingerprinter"),
        first: SyntheticAppender::open(&database)
            .expect("the root's appender")
            .next_sequence()
            .expect("the next sequence"),
        events: Vec::new(),
        sql: Vec::new(),
    };
    assert!(more.first > head);
    more.neutral(NOW_MS);
    more.append();
    open();
}

#[test]
fn r4_c_only_less_than_the_plan_goes() {
    let mut fixture = sample();
    let unheld = fixture.plan();
    let goes = (1..=unheld.head_sequence)
        .filter(|sequence| unheld.removes(*sequence))
        .collect::<Vec<_>>();
    let (of_the_plan, since) = (goes[3], goes[7]);
    // The plan keeps a record for a mark that is let go before the writing.
    fixture.inputs.holds = vec![hold(of_the_plan)];
    let plan = fixture.plan();
    assert_eq!(plan.remove.records, unheld.remove.records - 1);
    // After it the ledger grows by records of old times, and another mark is made.
    let head = plan.head_sequence;
    let mut more = Book {
        database: Arc::clone(&fixture.database),
        root: tempfile::tempdir().expect("a folder"),
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        fingerprinter: Sha256SecretFingerprinter::new(STATE_KEY).expect("fingerprinter"),
        first: head + 1,
        events: Vec::new(),
        sql: Vec::new(),
    };
    let grown = [STEP, LOOK, STEP].map(|kind| more.row(kind, None));
    more.append();
    fixture
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute_batch(&more.sql.join("; "))
        .expect("set the new records' columns");
    fixture.inputs.holds = vec![hold(since)];

    let written = written(&fixture, plan);
    let built = &written.built;
    assert_eq!(built.head_sequence, head + 3);
    assert_eq!(
        (built.removed.records, built.spared_records),
        (unheld.remove.records - 2, 1)
    );
    let comparison = written.compared(&fixture, written.folder.path(), &side(&fixture), None);
    assert!(comparison.passed(), "{comparison:?}");
    let stored = stored_sequences(
        &raw(&written.folder.path().join(DATABASE_FILE)),
        "ledger_events",
    );
    for sequence in [of_the_plan, since].into_iter().chain(grown) {
        assert!(stored.contains(&sequence), "{sequence} stays");
    }
    assert_eq!(
        stored,
        (1..=head + 3)
            .filter(|sequence| !goes.contains(sequence) || [of_the_plan, since].contains(sequence))
            .collect::<Vec<_>>()
    );
}

#[test]
fn r4_d_a_stop_in_any_pass_leaves_nothing_that_is_a_ledger_or_passes() {
    let fixture = sample();
    let plan = fixture.plan();
    for pass in [
        LedgerReclaimPass::Runs,
        LedgerReclaimPass::Copy,
        LedgerReclaimPass::Tables,
        LedgerReclaimPass::Indexes,
        LedgerReclaimPass::Finish,
    ] {
        let folder = tempfile::tempdir().expect("an empty folder");
        let inputs = with(&fixture, named_plan(plan.clone()), folder.path());
        let watch = LedgerReclaimWatch::new(move |progress| progress.pass == pass);
        let built =
            super::super::build(&fixture.database, &inputs, &watch, |_| {}).expect("an answer");
        assert_eq!(built, None, "{pass:?}");
        let path = folder.path().join(DATABASE_FILE);
        match pass {
            // Stopped before it began.
            LedgerReclaimPass::Runs => assert!(!path.exists()),
            // Every row is in it, but it is not closed and not on the disk for sure.
            LedgerReclaimPass::Finish => {
                let stopped = Written {
                    folder,
                    plan: inputs.plan,
                    plan_sha256: inputs.plan_sha256,
                    built: written(&fixture, plan.clone()).built,
                };
                let comparison =
                    stopped.compared(&fixture, stopped.folder.path(), &side(&fixture), None);
                assert_eq!(
                    failed(&comparison),
                    [LedgerReclaimCheck::SchemaSame],
                    "{comparison:?}"
                );
            }
            _ => {
                let format =
                    raw(&path).query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
                assert_ne!(format, Ok(3), "{pass:?}");
            }
        }
    }
    // Nobody is in the way of the next one.
    assert_eq!(written(&fixture, plan.clone()).built.removed, plan.remove);
}

#[test]
fn r4_e_each_check_finds_what_it_is_there_for() {
    use LedgerReclaimCheck as Check;
    let fixture = sample();
    let plan = fixture.plan();
    let written = written(&fixture, plan);
    let plan = &written.plan;
    let sides = side(&fixture);
    let goes = (1..=plan.head_sequence)
        .filter(|sequence| plan.removes(*sequence))
        .collect::<Vec<_>>();
    // The neutral record after the first step: of no run, no frame and no fact.
    let neutral = goes[0] + 1;
    assert!(!plan.removes(neutral));
    let plain = encode(neutral);
    let all_of = |sequence: i64| {
        ["ledger_artifacts", "ledger_links", "ledger_events"]
            .map(|table| format!("DELETE FROM {table} WHERE sequence={sequence}"))
            .join("; ")
    };
    let head = encode(plan.head_sequence);
    for (sql, expected) in [
        (
            "DROP INDEX ledger_links_run".to_owned(),
            vec![Check::SchemaSame],
        ),
        (
            "CREATE TABLE fixture_more (id INTEGER) STRICT".to_owned(),
            vec![Check::SchemaSame],
        ),
        ("PRAGMA user_version=2".to_owned(), vec![Check::SchemaSame]),
        (
            // The frame cleaner says at which record it was asked.
            all_of(head),
            vec![
                Check::HeadSame,
                Check::RecordsAccounted,
                Check::RecordsSame,
                Check::FramesSame,
            ],
        ),
        (
            all_of(plain),
            vec![Check::RecordsAccounted, Check::RecordsSame],
        ),
        (
            format!("UPDATE ledger_events SET canonical_record=X'00' WHERE sequence={plain}"),
            vec![Check::RecordsSame],
        ),
        (
            format!("UPDATE ledger_links SET task_id='fixture' WHERE sequence={plain}"),
            vec![Check::RecordsSame],
        ),
        (
            format!(
                "INSERT INTO ledger_links(sequence) VALUES({})",
                encode(goes[0])
            ),
            vec![Check::RecordsSame],
        ),
        (
            "UPDATE state_meta SET value='fixture'".to_owned(),
            vec![Check::TablesSame],
        ),
        (
            "DELETE FROM ledger_usage_tally WHERE segment=1".to_owned(),
            vec![Check::UsageAccounted],
        ),
        (
            "UPDATE ledger_usage_tally SET bytes=bytes-1 WHERE segment=0".to_owned(),
            vec![Check::UsageAccounted],
        ),
        (
            "DELETE FROM ledger_usage_tally WHERE segment=2; DELETE FROM ledger_usage_segments WHERE segment=2".to_owned(),
            vec![Check::UsageAccounted],
        ),
        (
            "UPDATE ledger_reclaimed_counts SET records=records+1 WHERE segment=1".to_owned(),
            vec![Check::ReclaimedTold],
        ),
        (
            "UPDATE ledger_reclaimed_runs SET state='partial'".to_owned(),
            vec![Check::ReclaimedTold],
        ),
        (
            "UPDATE ledger_reclaim_state SET facts_before_sequence=facts_before_sequence+1"
                .to_owned(),
            vec![Check::ReclaimedTold],
        ),
        (
            "UPDATE ledger_index SET value_sha256='fixture'".to_owned(),
            vec![Check::TablesSame, Check::NamedPresent],
        ),
        (
            UNPIN.to_owned(),
            vec![Check::RecordsSame, Check::FramesSame],
        ),
        // A row of the reclaimed records that is not what it was written as.
        (
            "UPDATE ledger_reclaimed SET records=records+1 WHERE segment=0".to_owned(),
            vec![Check::RecordsAccounted],
        ),
    ] {
        let changed = written.after(&sql);
        let comparison = written.compared(&fixture, changed.path(), &sides, None);
        assert_eq!(failed(&comparison), expected, "{sql}: {comparison:?}");
        assert!(!comparison.passed());
        let refusal = comparison.refusal().expect("it is none to use");
        assert_eq!(refusal.code(), "ledger_reclaim_build_mismatch");
        let outcome = refusal.outcome_values().expect("the check by its name");
        assert_eq!(
            outcome.value("name").and_then(serde_json::Value::as_str),
            expected.first().map(|check| check.as_str()),
            "{sql}"
        );
    }

    // A record more told as reclaimed, and gone, with a sound tag: the plan does not let it go.
    let root = written.as_root(&fixture);
    {
        let database =
            RuntimeDatabase::open_existing_for_start(root.path()).expect("the new database");
        crate::global::reclaim_for_test(
            &database,
            &[neutral],
            crate::global::ReclaimForTest::Reclaimed,
        )
        .expect("one more is gone");
    }
    let comparison = written.compared(&fixture, root.path(), &sides, None);
    assert_eq!(
        failed(&comparison),
        [Check::RecordsAccounted, Check::ReclaimedTold],
        "{comparison:?}"
    );

    // What the State of the new database names, and how far back its start reads.
    let whole = written.folder.path();
    let mut names = sides.clone();
    names.projection_sequences.insert(goes[0]);
    let comparison = written.compared(&fixture, whole, &names, None);
    assert_eq!(failed(&comparison), [Check::NamedPresent], "{comparison:?}");
    let mut starts = sides.clone();
    starts.starts.planning_checkpoint = Some(fixture.line - 1);
    let comparison = written.compared(&fixture, whole, &starts, None);
    assert_eq!(failed(&comparison), [Check::StartsSame], "{comparison:?}");
    // A rehearsed start read a record that is gone.
    let read = bits([neutral, goes[5]], plan.head_sequence);
    let comparison = written.compared(&fixture, whole, &sides, Some(&read));
    assert_eq!(
        failed(&comparison),
        [Check::StartReadsPresent],
        "{comparison:?}"
    );

    // The run index of the old database comes to list a failed run whose frames are gone.
    fixture
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute_batch(&format!(
            "INSERT INTO ledger_run_facts(sequence,run_id,instance_id,kind,key,code,timestamp_unix_ms) VALUES({},'{DONE_RUN}','{INSTANCE}','failed','fixture',NULL,{}); UPDATE ledger_events SET event_type='{CAPTURE}' WHERE sequence IN (SELECT MAX(sequence) FROM ledger_links WHERE run_id='{DONE_RUN}' AND sequence NOT IN (SELECT sequence FROM ledger_run_facts))",
            plain,
            encode(AT_MS)
        ))
        .expect("another run index");
    let comparison = written.compared(&fixture, whole, &sides, None);
    assert!(
        failed(&comparison).contains(&Check::LatestPresent),
        "{comparison:?}"
    );
}

#[test]
fn r4_f_a_plan_of_another_ledger_or_a_damaged_record_ends_it() {
    let fixture = sample();
    let plan = fixture.plan();
    let refused = |plan: LedgerReclaimPlan| {
        let folder = tempfile::tempdir().expect("an empty folder");
        let inputs = with(&fixture, named_plan(plan), folder.path());
        let watch = LedgerReclaimWatch::new(|_| false);
        let refused = super::super::build(&fixture.database, &inputs, &watch, |_| {})
            .expect_err("it is not written");
        let made = std::fs::read_dir(folder.path())
            .expect("the folder")
            .count();
        (refused, folder, made)
    };
    for (member, other) in [
        (
            "/plan/head_sequence",
            LedgerReclaimPlan {
                head_sequence: plan.head_sequence + 1,
                ..plan.clone()
            },
        ),
        (
            "/plan/head_sha256",
            LedgerReclaimPlan {
                head_sha256: Some(digest(b"fixture")),
                ..plan.clone()
            },
        ),
    ] {
        let (refused, _folder, made) = refused(other);
        assert_eq!(refused.code(), "ledger_reclaim_plan_mismatch", "{refused}");
        let outcome = refused.outcome_values().expect("the member");
        assert_eq!(outcome.value("field"), Some(&serde_json::json!(member)));
        assert_eq!(made, 0, "no file is made");
    }

    // The plan as it is on the disk, and with one thing of it changed.
    let out = tempfile::tempdir().expect("an empty folder");
    let plan_sha256 = plan.write(out.path()).expect("the three files");
    let read = || LedgerReclaimPlan::read(out.path());
    assert_eq!(
        read().expect("as it was written"),
        (plan_sha256, plan.clone())
    );
    let change = |name: &str, change: &dyn Fn(Vec<u8>) -> Vec<u8>| {
        let path = out.path().join(name);
        let whole = std::fs::read(&path).expect("a file of the plan");
        std::fs::write(&path, change(whole.clone())).expect("change it");
        let refused = read().expect_err("it is not what it was written as");
        std::fs::write(&path, whole).expect("as it was");
        refused
            .outcome_values()
            .and_then(|outcome| outcome.value("field"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let another = |from: &'static str, to: &'static str| {
        move |bytes: Vec<u8>| {
            let text = String::from_utf8(bytes).expect("text");
            assert!(text.contains(from), "{text}");
            text.replacen(from, to, 1).into_bytes()
        }
    };
    assert_eq!(
        change("plan.json", &another("reclaim-plan.v1", "reclaim-plan.v2")).as_deref(),
        Some("/schema")
    );
    assert_eq!(
        change(
            "plan.json",
            &another("\"dump_waits\": false", "\"dump_waits\": true")
        )
        .as_deref(),
        Some("/plan_sha256")
    );
    assert_eq!(
        change("plan.bits", &|mut bits| {
            bits[0] ^= 1;
            bits
        })
        .as_deref(),
        Some("/plan/bits")
    );
    let other_rules = tempfile::tempdir().expect("an empty folder");
    LedgerReclaimPlan {
        rule_version: plan.rule_version - 1,
        ..plan.clone()
    }
    .write(other_rules.path())
    .expect("a plan by the rules before");
    let refused_rules = LedgerReclaimPlan::read(other_rules.path()).expect_err("other rules");
    assert_eq!(
        refused_rules
            .outcome_values()
            .and_then(|outcome| outcome.value("field")),
        Some(&serde_json::json!("/plan/rule_version"))
    );

    // A record that stays whose bytes are not the ones it was written with.
    let stays = (1..=plan.head_sequence)
        .rfind(|sequence| !plan.removes(*sequence) && *sequence < fixture.line)
        .expect("a record that stays");
    fixture
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute_batch(&format!(
            "UPDATE ledger_events SET canonical_record=X'00' WHERE sequence={}",
            encode(stays)
        ))
        .expect("damage a record");
    let (refused, folder, _) = refused(plan.clone());
    assert_eq!(
        (refused.code(), refused.operation()),
        ("ledger_record_mismatch", "verify_sqlite_record"),
        "{refused}"
    );
    let format =
        raw(&folder.path().join(DATABASE_FILE))
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
    assert_ne!(format, Ok(3));
}

#[test]
fn r4_g_what_goes_now_is_told_first_and_too_little_of_the_plan_writes_nothing() {
    let mut fixture = sample();
    let plan = fixture.plan();
    let planned = plan.remove.records;
    assert!(
        planned > 100,
        "one of them is less than one in a hundred: {plan:?}"
    );
    // What was told, the answer, and how many files there are then.
    let asked = |fixture: &Fixture, plan: &LedgerReclaimPlan, max_spared_percent: u64| {
        let folder = tempfile::tempdir().expect("an empty folder");
        let inputs = LedgerReclaimBuildInputs {
            max_spared_percent,
            ..with(fixture, named_plan(plan.clone()), folder.path())
        };
        let watch = LedgerReclaimWatch::new(|_| false);
        let mut told = None;
        let answer = super::super::build(&fixture.database, &inputs, &watch, |judged| {
            let files = std::fs::read_dir(folder.path()).expect("the folder");
            assert_eq!(files.count(), 0, "it is told before a file is made");
            told = Some(*judged);
        });
        let made = std::fs::read_dir(folder.path())
            .expect("the folder")
            .count();
        (told.expect("it is always told"), answer, made)
    };
    let goes = |told: &LedgerReclaimJudged| {
        (
            told.planned_records,
            told.now_records,
            told.least_records,
            told.start_line.sequence,
        )
    };
    let refuses = |told: &LedgerReclaimJudged,
                   answer: GlobalLedgerResult<Option<LedgerReclaimBuilt>>,
                   made: usize| {
        let refusal = answer.expect_err("it is too little to write for");
        assert_eq!(
            (refusal.code(), refusal.operation()),
            ("ledger_reclaim_shortfall", "ledger_reclaim_build")
        );
        assert_eq!(refusal.detail(), Some(told.words().as_str()));
        let outcome = refusal.outcome_values().expect("how many");
        for (name, value) in [
            ("count", told.now_records),
            ("limit_count", told.least_records),
            ("ledger_sequence", told.start_line.sequence),
        ] {
            assert_eq!(outcome.value(name), Some(&serde_json::json!(value)));
        }
        assert_eq!(made, 0, "no file is made");
    };

    // All of it, and nothing of it may stay.
    let line = plan.start_line.sequence;
    let (told, answer, made) = asked(&fixture, &plan, 0);
    answer.expect("a new database").expect("nobody stopped it");
    assert_eq!(goes(&told), (planned, planned, planned, line));
    assert_eq!(told.start_line, plan.start_line);
    assert!(made > 0);

    // One record less, and the same of a request that lets one in a hundred stay.
    let first = (1..=plan.head_sequence)
        .find(|sequence| plan.removes(*sequence))
        .expect("a record that goes");
    fixture.inputs.holds = vec![hold(first)];
    let (told, answer, made) = asked(&fixture, &plan, 0);
    assert_eq!(goes(&told), (planned, planned - 1, planned, line));
    refuses(&told, answer, made);
    let (told, answer, _) = asked(&fixture, &plan, 1);
    let least = planned - planned / 100;
    assert_eq!(goes(&told), (planned, planned - 1, least, line));
    let built = answer.expect("a new database").expect("nobody stopped it");
    assert_eq!(built.spared_records, 1);

    // Nothing of it, for one place of the start line is not known, or a dump waits: that is refused
    // however much may stay.
    fixture.inputs.holds.clear();
    let known = fixture.inputs.starts;
    for (starts, words) in [
        (
            LedgerReclaimStarts {
                planning_checkpoint: None,
                ..known
            },
            "planning_checkpoint=unknown",
        ),
        (
            LedgerReclaimStarts {
                dump_waits: true,
                ..known
            },
            "dump_waits=true",
        ),
    ] {
        fixture.inputs.starts = starts;
        let (told, answer, made) = asked(&fixture, &plan, 100);
        assert_eq!(goes(&told), (planned, 0, 1, 1), "{words}");
        assert!(told.words().contains(words), "{}", told.words());
        refuses(&told, answer, made);
    }
    // A plan that lets nothing go itself is carried out all the same.
    let nothing = fixture.plan();
    let (told, answer, _) = asked(&fixture, &nothing, 0);
    assert_eq!(goes(&told), (0, 0, 0, 1));
    answer.expect("a new database").expect("nobody stopped it");
}

/// The records and the bytes of a segment's records of one type, below warning or from there on.
type Sums = BTreeMap<(u64, String, bool), (u64, u64)>;

/// What is there of a new database by its own rows, and what it says went, together.
fn there_and_gone(new: &Connection) -> Sums {
    let known = super::super::judge::severities().expect("the severities");
    let mut sums = Sums::new();
    let rows = new
        .prepare("SELECT sequence,event_type,severity,length(canonical_record) FROM ledger_events")
        .expect("its records")
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .expect("its records")
        .collect::<Result<Vec<_>, _>>()
        .expect("its records");
    for (sequence, name, severity, bytes) in rows {
        let segment =
            super::super::super::usage_tally::segment_of(super::super::super::decode(sequence));
        let (_, warning) = known
            .iter()
            .find(|(known, _)| *known == severity)
            .expect("a severity");
        let sum = sums.entry((segment, name, *warning)).or_default();
        *sum = (sum.0 + 1, sum.1 + bytes as u64);
    }
    let gone = new
        .prepare("SELECT segment,event_type,warning,records,bytes FROM ledger_reclaimed_counts")
        .expect("what went")
        .query_map([], |row| {
            Ok((
                (
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? == 1,
                ),
                (row.get::<_, i64>(3)? as u64, row.get::<_, i64>(4)? as u64),
            ))
        })
        .expect("what went")
        .collect::<Result<Vec<_>, _>>()
        .expect("what went");
    assert!(!gone.is_empty());
    for (of, (records, bytes)) in gone {
        let sum = sums.entry(of).or_default();
        *sum = (sum.0 + records, sum.1 + bytes);
    }
    sums
}

#[test]
fn r4_h_the_usage_tally_has_of_every_segment_what_is_there_and_what_went() {
    use LedgerReclaimCheck as Check;
    // Three segments, each of which the writer counted whole.
    let fixture = as_written();
    let plan = fixture.plan();
    assert!((129..=192).contains(&plan.head_sequence), "{plan:?}");
    // Of the first it has nothing, as of what a build before the tally wrote, and of the second a
    // record less than there were, as of one that began to count within it.
    change(
        &fixture,
        "DELETE FROM ledger_usage_tally WHERE segment=0; DELETE FROM ledger_usage_segments WHERE segment=0; UPDATE ledger_usage_tally SET records=records-1 WHERE segment=1 AND event_type='perf.summary'; UPDATE ledger_usage_segments SET records=records-1 WHERE segment=1",
    );
    let complete = |database: &RuntimeDatabase| {
        super::super::super::usage_tally::read(database, 0)
            .expect("the usage tally")
            .segments
            .iter()
            .map(|segment| (segment.segment, segment.complete))
            .collect::<Vec<_>>()
    };
    assert_eq!(complete(&fixture.database), [(1, false), (2, true)]);

    let written = written(&fixture, plan);
    let whole = written.folder.path();
    let comparison = written.compared(&fixture, whole, &side(&fixture), None);
    assert!(comparison.passed(), "{comparison:?}");
    let new = fixture
        .database
        .open_rebuilt(whole, DatabaseLocation::OpenExistingDatabase.location())
        .expect("the new database");
    assert_eq!(complete(&new), [(0, true), (1, true), (2, true)]);
    let tally = super::super::super::usage_tally::read(&new, 0).expect("the usage tally");
    let given = tally.segments.iter().map(|segment| segment.records);
    assert_eq!(given.sum::<u64>(), written.built.head_sequence);
    let told = tally
        .segments
        .iter()
        .flat_map(|segment| {
            segment.counts.iter().map(|count| {
                (
                    (segment.segment, count.event_type.clone(), count.warning),
                    (count.records, count.bytes),
                )
            })
        })
        .collect::<Sums>();
    assert_eq!(told, there_and_gone(&raw(&whole.join(DATABASE_FILE))));

    // A segment the writer had counted whole, and otherwise than its records come to.
    change(
        &fixture,
        "UPDATE ledger_usage_tally SET bytes=bytes+1 WHERE segment=2 AND event_type='command.received'",
    );
    let comparison = written.compared(&fixture, whole, &side(&fixture), None);
    assert_eq!(
        failed(&comparison),
        [Check::UsageAccounted],
        "{comparison:?}"
    );
    let told = found(&comparison, Check::UsageAccounted);
    assert!(
        told.starts_with("counted_before segment=2 ") && told.contains(" type=command.received "),
        "{told}"
    );

    // A root no build with the tally has opened: the new database has none either, and its first
    // writer makes it.
    change(
        &fixture,
        "DROP TABLE ledger_usage_tally; DROP TABLE ledger_usage_segments",
    );
    let written = self::written(&fixture, fixture.plan());
    let comparison = written.compared(&fixture, written.folder.path(), &side(&fixture), None);
    assert!(comparison.passed(), "{comparison:?}");
}

#[test]
fn r4_i_a_check_that_is_not_passed_names_the_file_the_run_and_the_types() {
    use LedgerReclaimCheck as Check;
    let fixture = sample();
    let plan = fixture.plan();
    let goes = (1..=plan.head_sequence)
        .filter(|sequence| plan.removes(*sequence))
        .collect::<Vec<_>>();
    let head = plan.head_sequence;
    let written = written(&fixture, plan);

    // Without its pin the frame cleaner does not know the frame.
    let unpinned = written.after(UNPIN);
    let comparison = written.compared(&fixture, unpinned.path(), &side(&fixture), None);
    let told = found(&comparison, Check::FramesSame);
    let old = format!("live switches=on file={} old=[class=", artifact_text(1));
    assert!(
        told.starts_with(&old)
            && told.contains(&format!("run={LIVE_RUN}"))
            && told.ends_with("new=[none]"),
        "{told}"
    );

    // Two steps and an observation a rehearsed start read: the steps first.
    let read = bits([goes[0], goes[1], goes[2]], head);
    let comparison = written.compared(
        &fixture,
        written.folder.path(),
        &side(&fixture),
        Some(&read),
    );
    assert_eq!(failed(&comparison), [Check::StartReadsPresent]);
    assert_eq!(
        found(&comparison, Check::StartReadsPresent),
        format!("sequence={} records=3 types={STEP}:2,{LOOK}:1", goes[0])
    );

    // The one record of a run that names what a record of the Lab names, and goes.
    let mut book = Book::new();
    let anchor = book.row(LOOK, None);
    book.set(anchor, "origin_source", "lab");
    let step = book.row(STEP, Some(DONE_RUN));
    book.ends(DONE_RUN, "completed", None);
    for sequence in [anchor, step] {
        book.sql.push(format!(
            "UPDATE ledger_links SET correlation_id='{CORRELATION}' WHERE sequence={}",
            encode(sequence)
        ));
    }
    let fixture = book.finish();
    let plan = fixture.plan();
    assert!(plan.removes(step) && !plan.removes(anchor), "{plan:?}");
    let written = self::written(&fixture, plan);
    let comparison = written.compared(&fixture, written.folder.path(), &side(&fixture), None);
    assert_eq!(failed(&comparison), [Check::StartsSame], "{comparison:?}");
    assert_eq!(
        found(&comparison, Check::StartsSame),
        format!("lab_relations run={DONE_RUN} only_in=old differing=1")
    );
}

#[test]
fn r4_k13_what_the_open_of_a_start_reads_back_over_stays_and_is_in_the_new_database() {
    use LedgerReclaimRule as Rule;
    let FarApart {
        fixture,
        older,
        read_back,
    } = starts_far_apart();
    let plan = fixture.plan();
    assert_eq!(plan.start_line.sequence, fixture.line, "{plan:?}");
    assert_eq!(
        kept(&plan),
        BTreeMap::from([
            // The first and the last summary of the epoch that is read back whole.
            (Rule::AfterStartLine, 2),
            (Rule::LastNamed, 1),
            (Rule::ReadBackByStart, read_back.len() as u64),
        ]),
        "{plan:?}"
    );
    let goes = (1..=plan.head_sequence)
        .filter(|sequence| plan.removes(*sequence))
        .collect::<Vec<_>>();
    assert_eq!(
        goes, older,
        "the ones no open reads go, and nothing else: {plan:?}"
    );
    let out = tempfile::tempdir().expect("an empty folder");
    plan.write(out.path()).expect("the three files");
    let page = std::fs::read_to_string(out.path().join("plan.md")).expect("the owner's page");
    assert!(page.contains("启动时往回找会读到的性能记录 40"), "{page}");

    // The least, the default and the most rows a page may have.
    let read = read_by_opens(
        &fixture,
        &[1, DEFAULT_HISTORY_PAGE_ROWS, MAX_HISTORY_PAGE_ROWS],
    );
    for sequence in &read_back {
        assert!(
            read.has(*sequence),
            "{sequence} is read: the rule is needed"
        );
    }
    assert_eq!(
        read.each()
            .filter(|sequence| plan.removes(*sequence))
            .collect::<Vec<_>>(),
        Vec::<u64>::new(),
        "no open reads anything that goes"
    );

    let written = written(&fixture, plan);
    let whole = written.folder.path();
    let comparison = written.compared(&fixture, whole, &side(&fixture), Some(&read.0));
    assert!(
        comparison.passed()
            && comparison
                .checks
                .iter()
                .any(|result| result.check == LedgerReclaimCheck::StartReadsPresent),
        "{comparison:?}"
    );
    let stored = stored_sequences(&raw(&whole.join(DATABASE_FILE)), "ledger_events")
        .into_iter()
        .collect::<BTreeSet<_>>();
    assert!(read_back.iter().all(|sequence| stored.contains(sequence)));
    assert!(older.iter().all(|sequence| !stored.contains(sequence)));
}

#[test]
fn r4_j_the_time_of_each_pass_is_told_and_a_watch_beside_has_its_own() {
    use LedgerReclaimPass as Pass;
    let now = Arc::new(AtomicU64::new(0));
    let (clock, looks) = (Arc::clone(&now), Arc::new(Mutex::new(Vec::new())));
    let seen = Arc::clone(&looks);
    let watch = LedgerReclaimWatch::timed(
        move |progress| {
            let mut seen = seen.lock().expect("the looks");
            seen.push((progress.pass, progress.sequence));
            progress.sequence == 99
        },
        move || clock.load(Ordering::SeqCst),
    );
    let at = |ms: u64| now.store(ms, Ordering::SeqCst);
    let step = |pass, elapsed_ms| LedgerReclaimStep { pass, elapsed_ms };
    at(5);
    watch.begin(Pass::Copy, 9);
    at(25);
    let beside = watch.beside();
    beside.begin(Pass::Structure, 0);
    at(30);
    watch.begin(Pass::Digest, 0);
    at(37);
    watch.begin(Pass::Copy, 9);
    at(40);
    // The one that is asked ends its own pass alone.
    assert_eq!(
        beside.steps(),
        [
            step(Pass::Copy, 25),
            step(Pass::Structure, 15),
            step(Pass::Digest, 7)
        ]
    );
    let all = [
        step(Pass::Copy, 28),
        step(Pass::Structure, 15),
        step(Pass::Digest, 7),
    ];
    assert_eq!(watch.steps(), all);
    at(90);
    assert_eq!(
        (watch.steps().as_slice(), watch.elapsed_ms()),
        (&all[..], 90)
    );

    // One look for both, and told to stop by one of them both stop, without another look.
    assert!(!watch.asks_to_stop());
    beside.at(99);
    assert!(beside.asks_to_stop());
    assert!(watch.stopped() && watch.asks_to_stop() && beside.stopped());
    assert_eq!(
        *looks.lock().expect("the looks"),
        [(Pass::Copy, 0), (Pass::Structure, 99)]
    );
}
