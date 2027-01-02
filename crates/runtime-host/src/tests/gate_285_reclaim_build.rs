// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-maintenance reclaim-build` (Workflow #285 R4; `contracts/ledger-maintenance.md`, "A database
//! without the reclaimed records"), through `RuntimeHost::ledger_reclaim_build` on roots real Runtimes
//! wrote. What the writing and each check do on their own is the ledger's `gate_285_r4`.
//! - r4_h1: a stopped root gives a new database that passes, beside it `build.json`, whose record says
//!   which file it is of, what it was made from and how long each pass took; no file of the root and not
//!   its log changes but the owner journal. Compared again it passes and nothing is written. A Runtime
//!   starts on it in the place of the old one, and what it then publishes is in it.
//! - r4_h2: a marked copy whose log was not merged, as one taken of a writer at work is, gives a new
//!   database with what is in the log alone; neither its file nor its log changes, no owner journal
//!   appears in it, and the record says that it was a copy.
//! - r4_h3: stopped in any part it leaves no `build.json` and is not written into again. What was not
//!   written to its end is not compared either; what was is, as often as asked, and stays one that may
//!   not be used.
//! - r4_h4: what cannot be carried out is refused with the member that is wrong, a folder given no frame
//!   of among it, as is a folder to sort in that lies in the root, and a running Runtime refuses it.
//! - r4_h5: a record the plan let go stays when a person marked it after the plan, and so does everything
//!   the ledger came to have since; a mark from an exported list does the same.
//! - r4_h6: with `ledger_observer.start_read_log_path` a Runtime on a copy of the root writes which
//!   records it read, at the end of its start and with the same and more at the end of its close, without
//!   it nothing, and a start that cannot write it fails; what it read, the background check's reads
//!   aside, is none of what the plan lets go, and a log that names a record that is gone fails the
//!   comparison.
//! - r4_h7: the three checks of the files themselves, each against the one thing it is there for: an old
//!   database written to meanwhile, a new one whose pages do not fit together, and one changed in a byte
//!   nothing reads. The first is compared again without being written again, and still may not be used.
//! - r4_h8: a dump that came after the plan keeps every record: that is told before anything is written,
//!   and nothing is.
//! - r4_h9 (the facts of `contracts/instance-fact-store.md`, "History without some records"): from the
//!   plan's watermark on the new database tells the facts the old one told, and a start loads the same
//!   from both. Of the facts through it a mark keeps one from among those that go, and two readings were
//!   published between what ended the one before them and its `fact.invalidated`, one of which comes
//!   after the watermark. One step ends a reading and by its own record one it adjusted, and an old
//!   reading of another key stands before each of the two `fact.invalidated`: the one before the
//!   adjusted reading's goes; the other the start of a Runtime on a copy of the root reads, so it stays,
//!   by the plan's rule for that alone, and with that start's log the new database passes, which has it.
//!   Of a reading whose `fact.invalidated` follows what ended it at once the plan keeps nothing that a
//!   start looks at, for there is nothing there: the step goes and so does the replaced reading of
//!   another key before it. The new database's start then looks at the publication of the ended reading
//!   itself, and has the same facts, that one not among them.

use super::super::gate_285_r3::{ONE, TWO, ends, published, snapshots, told};
use super::super::gate_285_r6::{change, changed, lab};
use super::super::gate_422_ln2::{BASE_MS, Fixture, loaded_reading};
use super::*;
use crate::{
    LEDGER_RECLAIM_BUILD_FILE, LEDGER_RECLAIM_WRITTEN_FILE, LedgerReclaimBuildReceipt,
    LedgerReclaimBuildRecord, LedgerReclaimBuildRequest, LedgerReclaimPass, LedgerReclaimRoot,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, LedgerHeld, LedgerHold, LedgerHoldAction,
    LedgerHoldReason, LedgerHoldsFile, RuntimeConfigManifest,
};
use actingcommand_ledger::LedgerReclaimCheck;
use actingcommand_runtime_config::ledger_observer::{
    OPEN_VERIFY_TAIL_RECORDS, START_READ_LOG_PATH,
};
use actingcommand_runtime_database::INTEGRITY_KEY_FILE;

const BUILD_SCHEMA: &str = "actingcommand.ledger-reclaim-build-request.v1";
const OPERATION: actingcommand_contract::outcome::Location =
    DatabaseLocation::OpenExistingDatabase.location();
/// What a database that was just written passes, without a start's log.
const CHECKS: [LedgerReclaimCheck; 13] = [
    LedgerReclaimCheck::SchemaSame,
    LedgerReclaimCheck::HeadSame,
    LedgerReclaimCheck::RecordsAccounted,
    LedgerReclaimCheck::RecordsSame,
    LedgerReclaimCheck::TablesSame,
    LedgerReclaimCheck::ReclaimedTold,
    LedgerReclaimCheck::UsageAccounted,
    LedgerReclaimCheck::NamedPresent,
    LedgerReclaimCheck::LatestPresent,
    LedgerReclaimCheck::StartsSame,
    LedgerReclaimCheck::FramesSame,
    LedgerReclaimCheck::StructureSound,
    LedgerReclaimCheck::SourceUnchanged,
];

type Answer = Result<LedgerReclaimBuildReceipt, LedgerMaintenanceFailure>;

/// The request file `members` are, with the schema, read as actingd reads it.
fn asked(
    members: &serde_json::Value,
) -> Result<LedgerReclaimBuildRequest, LedgerMaintenanceFailure> {
    let desk = TempDir::new().expect("a folder for the request");
    let mut file = serde_json::json!({ "schema": BUILD_SCHEMA });
    for (name, value) in members.as_object().expect("the request's members") {
        file[name] = value.clone();
    }
    let path = desk.path().join("request.json");
    fs::write(&path, file.to_string()).expect("write the request");
    LedgerReclaimBuildRequest::read(&path)
}

fn build(root: &TempDir, members: &serde_json::Value) -> Answer {
    build_looked_at(root, members, |_| false)
}

fn build_looked_at(
    root: &TempDir,
    members: &serde_json::Value,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Answer {
    RuntimeHost::ledger_reclaim_build(config(root), &asked(members)?, look, |_| {})
}

/// A plan of `root` in a folder of its own, and the members of the request that carries it out into
/// `out`, of a root without frames.
fn planned(root: &TempDir, out: &Path) -> (TempDir, serde_json::Value) {
    let now = newest(root);
    let folder = TempDir::new().expect("an empty folder");
    let receipt = plan(root, before(folder.path(), now)).expect("a plan");
    assert!(receipt.remove.records > 0, "{receipt:?}");
    let members = serde_json::json!({
        "plan_dir": folder.path(),
        "plan_sha256": receipt.plan_sha256,
        "out_dir": out,
        "no_frames_in": FRAME_FOLDERS,
    });
    (folder, members)
}

/// The files of `root` but its owner journal, and the bytes of its log.
fn everything(root: &Path) -> (BTreeMap<PathBuf, Vec<u8>>, Vec<u8>) {
    let mut of_root = files(root);
    of_root.remove(Path::new(OWNER_JOURNAL));
    (of_root, fs::read(log(root)).unwrap_or_default())
}

/// The sequences of the plan in `folder` that would go.
fn goes(folder: &Path) -> Vec<u64> {
    sequences(&fs::read(folder.join("plan.bits")).expect("plan.bits"))
}

/// The sequences whose bits are set, as a plan and the log of a start have them.
fn sequences(bits: &[u8]) -> Vec<u64> {
    (0_u64..)
        .zip(
            bits.iter()
                .flat_map(|byte| (0..8).map(move |bit| byte & (1 << bit) != 0)),
        )
        .filter_map(|(at, set)| set.then_some(at + 1))
        .collect()
}

/// A Runtime on a copy of the closed `root`, and the copy. Its start authenticates the newest record
/// alone: the whole of so short a ledger would be its tail otherwise. With `log` it says there what it
/// read.
fn rehearsed(
    root: &TempDir,
    instance: InstanceId,
    log: Option<&Path>,
) -> (RuntimeHostResult<RuntimeHost>, TempDir) {
    let copy = TempDir::new().expect("a copy of the root");
    write_files(copy.path(), files(root.path()));
    let explicit = |key: &str, value| ConfigParameter {
        key: key.to_owned(),
        value,
        source: ConfigParameterSource::Explicit,
        settable: false,
    };
    let mut parameters = vec![explicit(OPEN_VERIFY_TAIL_RECORDS, FactScalar::Integer(1))];
    parameters.extend(log.map(|log| {
        let path = FactScalar::String(log.display().to_string());
        explicit(START_READ_LOG_PATH, path)
    }));
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    let host = RuntimeHost::start(
        config(&copy).with_config_manifest(RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        }),
        Arc::new(FakeProvider::one(
            "node.a",
            instance,
            Arc::new(FakeState::default()),
        )),
    );
    (host, copy)
}

/// A number read from the new database in `folder`, with the key of `root`.
fn read_new(root: &Path, folder: &Path, sql: &str) -> i64 {
    let source = RuntimeDatabase::open_existing_unchecked(root).expect("the old database");
    let new = source
        .open_rebuilt(folder, OPERATION)
        .expect("the new database");
    let connection = new.connection(OPERATION).expect("its connection");
    connection
        .query_row(sql, [], |row| row.get(0))
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

/// How many rows the new database in `folder` has of the record at `sequence`.
fn rows_of(root: &Path, folder: &Path, sequence: u64) -> i64 {
    // As the ledger's tables store a sequence.
    let stored = (sequence ^ (1 << 63)) as i64;
    read_new(
        root,
        folder,
        &format!("SELECT COUNT(*) FROM ledger_events WHERE sequence={stored}"),
    )
}

#[test]
fn r4_h1_a_stopped_root_gives_a_database_a_runtime_starts_on() {
    let instance = instance_id();
    let root = root_of_five_starts_with(instance);
    let out = TempDir::new().expect("an empty folder");
    let (folder, mut members) = planned(&root, out.path());
    members["approved_by"] = "fixture".into();
    let untouched = everything(root.path());
    let old = fs::metadata(root.path().join(DATABASE_FILE)).expect("the old file");
    let receipt = build(&root, &members).expect("a new database");
    assert!(
        everything(root.path()) == untouched,
        "a file of the old root or its log changed"
    );
    assert_eq!(receipt.status, "reclaim-build-sqlite");
    assert!(receipt.qualified && !receipt.activated);
    assert_eq!(receipt.checks, CHECKS);
    let gone = goes(folder.path());
    assert_eq!(receipt.removed.records, gone.len() as u64);
    assert_eq!(receipt.spared_records, Some(0));
    assert_eq!(
        receipt.left.records + receipt.removed.records,
        receipt.head_sequence
    );
    assert!(
        gone.iter()
            .all(|sequence| rows_of(root.path(), out.path(), *sequence) == 0)
    );

    let record = LedgerReclaimBuildRecord::read(out.path()).expect("it is one to use");
    assert_eq!(record.database, receipt.database);
    assert_eq!(record.plan_sha256, receipt.plan_sha256);
    assert_eq!(record.checks, CHECKS);
    assert_eq!(record.approved_by.as_deref(), Some("fixture"));
    let new = fs::read(out.path().join(DATABASE_FILE)).expect("the new file");
    assert_eq!(
        (record.database.byte_count, record.database.sha256.clone()),
        (new.len() as u64, digest(&new))
    );
    assert!(!out.path().join(INTEGRITY_KEY_FILE).exists());

    // What it was made from.
    let modified = old
        .modified()
        .expect("when it was last written")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a time of ours");
    let source = &record.source;
    assert_eq!(
        (source.root, source.copied_at_unix_ms, source.database_bytes),
        (LedgerReclaimRoot::Stopped, None, old.len())
    );
    assert_eq!(
        source.database_modified_unix_ms.map(u128::from),
        Some(modified.as_millis())
    );
    assert_eq!(
        (source.log.byte_count, source.log.sha256.clone()),
        (0, digest(b"")),
        "a closed root's log holds nothing"
    );
    // And how long it took: each pass once, whichever of two that ran at once began first.
    let mut passes = record
        .steps
        .iter()
        .map(|step| step.pass.as_str())
        .collect::<Vec<_>>();
    passes.sort_unstable();
    assert_eq!(
        passes,
        [
            "compare",
            "copy",
            "digest",
            "finish",
            "frames",
            "indexes",
            "named",
            "open",
            "records",
            "runs",
            "structure",
            "tables",
        ]
    );
    assert!(
        record
            .steps
            .iter()
            .all(|step| step.elapsed_ms <= record.elapsed_ms),
        "{record:?}"
    );
    assert_eq!(
        (&receipt.steps, receipt.elapsed_ms),
        (&record.steps, record.elapsed_ms)
    );

    // Compared again: nothing is written, and the same passes.
    let before_comparison = files(out.path());
    members["compare"] = true.into();
    let compared = build(&root, &members).expect("the two are as they were");
    assert_eq!(compared.status, "reclaim-compare-sqlite");
    assert!(compared.qualified);
    assert_eq!(compared.spared_records, None);
    assert!(compared.checks.contains(&LedgerReclaimCheck::FileSame));
    assert!(
        files(out.path()) == before_comparison,
        "a comparison writes"
    );
    assert!(everything(root.path()) == untouched);
    // A record of it that is not as it was written is none, and the folder is then not compared.
    let path = out.path().join(LEDGER_RECLAIM_BUILD_FILE);
    let whole = fs::read_to_string(&path).expect("build.json");
    for (from, to) in [
        ("\"qualified\": true", "\"qualified\": false"),
        ("\"spared_records\": 0", "\"spared_records\": 1"),
    ] {
        assert!(whole.contains(from), "{whole}");
        fs::write(&path, whole.replacen(from, to, 1)).expect("change it");
        let refusal = build(&root, &members).expect_err("no qualified database");
        assert_eq!(refused(&refusal), arguments("/out_dir"), "{refusal}");
    }
    fs::write(&path, whole).expect("as it was");

    // In the place of the old one, with the key and everything else of its root.
    let place = TempDir::new().expect("a root of its own");
    write_files(place.path(), files(root.path()));
    fs::copy(
        out.path().join(DATABASE_FILE),
        place.path().join(DATABASE_FILE),
    )
    .expect("put it in place");
    started(&place, instance)
        .close()
        .expect("a Runtime starts on it, writes and closes");
    let verified = RuntimeHost::maintain_ledger(
        config(&place),
        crate::LedgerMaintenanceRequest {
            operation: crate::LedgerMaintenanceOperation::Verify,
            backup: None,
            target: None,
            artifact_root: None,
            limits: Default::default(),
            frame_query: false,
            full: false,
        },
    )
    .expect("and it verifies");
    assert_eq!(verified.status, "verified-sqlite-bounded");
}

#[test]
fn r4_h2_a_copy_with_its_log_is_read_with_it_and_neither_changes() {
    const NOTED: &str = "SELECT COUNT(*) FROM state_meta WHERE key='fixture'";
    let root = root_of_five_starts();
    // A writer at work: what it committed last is in its log alone, and the copy is taken of both files
    // while it holds them open.
    let writing = copied(&root);
    let database =
        RuntimeDatabase::open_existing(writing.path(), false).expect("the state database");
    database
        .connection(OPERATION)
        .expect("the state database's connection")
        .execute_batch("INSERT INTO state_meta(key,value) VALUES('fixture','in the log alone')")
        .expect("a commit");
    let copy = TempDir::new().expect("the copy's root");
    write_files(copy.path(), files(writing.path()));
    let committed = fs::read(log(writing.path())).expect("the log in use");
    assert!(!committed.is_empty());
    fs::write(log(copy.path()), &committed).expect("copy the log");
    drop(database);

    let desk = TempDir::new().expect("a folder for the list");
    let list = desk.path().join("files.txt");
    let listed = listing(root.path());
    fs::write(&list, &listed).expect("the list of its files");
    put(copy.path(), &mark(copy.path(), &listed));
    let untouched = files(copy.path());

    let out = TempDir::new().expect("an empty folder");
    let folder = TempDir::new().expect("an empty folder");
    let mut of_plan = before(folder.path(), newest(&root));
    of_plan["files_list"] = serde_json::json!(list);
    let plan_receipt = plan(&copy, of_plan).expect("a plan of the copy");
    let mut members = serde_json::json!({
        "plan_dir": folder.path(),
        "plan_sha256": plan_receipt.plan_sha256,
        "out_dir": out.path(),
        "no_frames_in": FRAME_FOLDERS,
    });
    let unlisted = build(&copy, &members).expect_err("the frames of a copy have to be listed");
    assert_eq!(refused(&unlisted), arguments("/files_list"));
    members["files_list"] = serde_json::json!(list);
    let receipt = build(&copy, &members).expect("a new database of the copy");
    assert_eq!(receipt.copied_at_unix_ms, Some(COPIED_AT_MS));
    let source = LedgerReclaimBuildRecord::read(out.path())
        .expect("it passed")
        .source;
    assert_eq!(
        (source.root, source.copied_at_unix_ms),
        (LedgerReclaimRoot::Copy, Some(COPIED_AT_MS)),
        "whoever puts it in place of a root can tell that it is of none"
    );
    assert_eq!(
        (source.log.byte_count, source.log.sha256),
        (committed.len() as u64, digest(&committed))
    );
    members["compare"] = true.into();
    build(&copy, &members).expect("compared again");
    assert!(
        files(copy.path()) == untouched,
        "no file changes or appears, the owner journal neither"
    );
    assert!(
        fs::read(log(copy.path())).expect("the copy's log") == committed,
        "nor does the log"
    );
    assert_eq!(
        read_new(copy.path(), out.path(), NOTED),
        1,
        "what was in the log alone is in the new database"
    );
}

#[test]
fn r4_h3_a_stop_anywhere_leaves_no_word_that_the_database_may_be_used() {
    let root = root_of_five_starts();
    let parent = TempDir::new().expect("a folder for the answers");
    let (_folder, members) = planned(&root, parent.path());
    for (pass, written) in [
        (LedgerReclaimPass::Copy, false),
        (LedgerReclaimPass::Indexes, false),
        (LedgerReclaimPass::Finish, false),
        (LedgerReclaimPass::Compare, true),
        (LedgerReclaimPass::Structure, true),
    ] {
        let out = parent.path().join(pass.as_str());
        let mut members = members.clone();
        members["out_dir"] = serde_json::json!(out);
        let refusal = build_looked_at(&root, &members, move |progress| progress.pass == pass)
            .expect_err("it was stopped");
        assert_eq!(
            shape(&refusal).0,
            "maintenance_check_interrupted",
            "{refusal}"
        );
        assert!(out.join(DATABASE_FILE).exists(), "{pass:?}");
        assert!(!out.join(LEDGER_RECLAIM_BUILD_FILE).exists(), "{pass:?}");
        LedgerReclaimBuildRecord::read(&out).expect_err("it is none to use");
        assert_eq!(
            out.join(LEDGER_RECLAIM_WRITTEN_FILE).exists(),
            written,
            "{pass:?}"
        );

        // It is not written over.
        let again = build(&root, &members).expect_err("the folder is not empty");
        assert_eq!(refused(&again), arguments("/out_dir"), "{again}");
        members["compare"] = true.into();
        if !written {
            let compared = build(&root, &members).expect_err("nothing says that it is whole");
            assert_eq!(refused(&compared), arguments("/out_dir"), "{compared}");
            continue;
        }
        // Its comparison is made up for, twice the same, and makes it none to use.
        let left = files(&out);
        for _ in 0..2 {
            let compared = build(&root, &members).expect("what was written is whole");
            assert_eq!(compared.status, "reclaim-compare-sqlite");
            assert!(!compared.qualified, "{compared:?}");
            assert_eq!(compared.checks, CHECKS);
        }
        assert!(files(&out) == left, "a comparison writes");
        LedgerReclaimBuildRecord::read(&out).expect_err("it is still none to use");
    }
    let mut members = members;
    members["out_dir"] = serde_json::json!(parent.path().join("whole"));
    build(&root, &members).expect("the root was given back each time");
}

#[test]
fn r4_h4_what_cannot_be_carried_out_is_refused_with_its_member() {
    let instance = instance_id();
    let root = root_of_five_starts_with(instance);
    let out = TempDir::new().expect("an empty folder");
    let (_folder, whole) = planned(&root, out.path());
    let with = |name: &str, value: serde_json::Value| {
        let mut members = whole.clone();
        members[name] = value;
        members
    };
    let desk = TempDir::new().expect("a folder");
    let file = |name: &str, bytes: &[u8]| {
        let path = desk.path().join(name);
        fs::write(&path, bytes).expect("a file of the request");
        serde_json::json!(path)
    };
    let untouched = everything(root.path());
    for (members, member) in [
        (with("schema", "fixture".into()), "/schema"),
        (with("delete", true.into()), ""),
        (
            with("progress_interval_ms", 0.into()),
            "/progress_interval_ms",
        ),
        (with("cache_bytes", 1.into()), "/cache_bytes"),
        (with("sort_threads", 9.into()), "/sort_threads"),
        (
            with("max_spared_percent", 101.into()),
            "/max_spared_percent",
        ),
        (with("approved_by", " ".into()), "/approved_by"),
        (
            with("plan_dir", serde_json::json!(desk.path())),
            "/plan_dir",
        ),
        (
            with("plan_sha256", digest(b"another").into()),
            "/plan_sha256",
        ),
        (
            with("start_read_log", file("no-start.bits", &[0; 8])),
            "/start_read_log",
        ),
        (with("files_list", file("files.txt", b"\n")), "/files_list"),
        // The two frame folders are given no frame, and that has to be said of both.
        (
            with("no_frames_in", serde_json::json!(["artifacts"])),
            "/no_frames_in",
        ),
        (with("holds_file", file("holds.json", b"{}")), "/holds_file"),
        (
            with("temp_dir", serde_json::json!(desk.path().join("missing"))),
            "/temp_dir",
        ),
        (with("compare", true.into()), "/out_dir"),
    ] {
        let refusal = build(&root, &members).expect_err("it is not carried out");
        assert_eq!(refused(&refusal), arguments(member), "{refusal}");
        assert!(empty(out.path()), "{members}");
    }
    // SQLite's files are none of the root's either.
    let in_the_root = with("temp_dir", serde_json::json!(root.path().join("ledger")));
    let refusal = build(&root, &in_the_root).expect_err("it would sort in the root");
    assert_eq!(shape(&refusal).0, "maintenance_paths_overlap", "{refusal}");
    assert!(empty(out.path()));
    assert!(everything(root.path()) == untouched);

    let host = started(&root, instance);
    let refusal = build(&root, &whole).expect_err("the Runtime holds the root");
    assert_eq!(shape(&refusal).0, "owner_conflict", "{refusal}");
    assert!(empty(out.path()));
    host.close().expect("the Runtime closes as usual");
}

#[test]
fn r4_h5_what_was_marked_or_recorded_after_the_plan_stays() {
    let instance = instance_id();
    let root = root_of_five_starts_with(instance);
    let out = TempDir::new().expect("an empty folder");
    let (folder, mut members) = planned(&root, out.path());
    let planned_head = stored(folder.path())["plan"]["head_sequence"]
        .as_u64()
        .expect("where the plan ends");
    let gone = goes(folder.path());
    let (marked, listed) = (gone[0], gone[gone.len() - 1]);
    assert!(gone.len() >= 3, "one goes beside the two: {gone:?}");
    let hold = |name: &str, sequence: u64| LedgerHold {
        name: name.to_owned(),
        held: LedgerHeld::Range {
            instance_id: None,
            from_sequence: sequence,
            to_sequence: sequence,
            from_unix_ms: 1,
            to_unix_ms: 1,
        },
        reason: LedgerHoldReason::new("fixture").expect("a reason"),
        marked_by: "lab".to_owned(),
        marked_at_unix_ms: 1,
    };
    // A Runtime ran on it since, in which a person marked a record the plan lets go.
    let host = started(&root, instance);
    let mut client = lab(&host);
    let holds = vec![hold("after-the-plan", marked)];
    assert_eq!(
        changed(&change(&mut client, LedgerHoldAction::Import { holds })).total,
        1
    );
    drop(client);
    host.close().expect("close the Runtime");
    let desk = TempDir::new().expect("a folder for the list");
    let list = desk.path().join("holds.json");
    let exported = LedgerHoldsFile::new(vec![hold("from-a-list", listed)]);
    fs::write(
        &list,
        serde_json::to_vec(&exported).expect("the exported list"),
    )
    .expect("the list of holds");
    members["holds_file"] = serde_json::json!(list);
    // Two records of a handful, and what the other start keeps, are more than one in ten.
    members["max_spared_percent"] = 100.into();

    let receipt = build(&root, &members).expect("a new database");
    assert!(receipt.head_sequence > planned_head);
    let spared = receipt.spared_records.expect("how many stayed");
    assert!(spared >= 2, "{receipt:?}");
    assert_eq!(receipt.removed.records, gone.len() as u64 - spared);
    for sequence in [marked, listed]
        .into_iter()
        .chain(planned_head + 1..=receipt.head_sequence)
    {
        assert_eq!(
            rows_of(root.path(), out.path(), sequence),
            1,
            "{sequence} stays"
        );
    }
}

#[test]
fn r4_h7_a_file_written_to_meanwhile_damaged_or_changed_does_not_pass() {
    let root = root_of_five_starts();
    let parent = TempDir::new().expect("a folder for the answers");
    let (_folder, mut members) = planned(&root, parent.path());
    // The code, the first check that did not pass, and how many did not.
    let failed = |refusal: &LedgerMaintenanceFailure| {
        let value = |name: &str| refusal.outcome().value(name).cloned();
        (shape(refusal).0, value("name"), value("count"))
    };
    let mismatch = |name: &str, count: u64| {
        (
            "ledger_reclaim_build_mismatch".to_owned(),
            Some(serde_json::json!(name)),
            Some(serde_json::json!(count)),
        )
    };

    let out = parent.path().join("written-to");
    members["out_dir"] = serde_json::json!(out);
    let source = root.path().join(DATABASE_FILE);
    let refusal = build_looked_at(&root, &members, move |progress| {
        if progress.pass == LedgerReclaimPass::Structure {
            fs::File::options()
                .write(true)
                .open(&source)
                .and_then(|file| {
                    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
                })
                .expect("the time of the old file's last write");
        }
        false
    })
    .expect_err("somebody else writes to the old database");
    assert_eq!(
        failed(&refusal),
        mismatch("source_unchanged", 1),
        "{refusal}"
    );
    assert!(!out.join(LEDGER_RECLAIM_BUILD_FILE).exists());
    // Nobody writes to it any more: what was written is held against it again, and passes, which
    // does not make it one to use.
    members["compare"] = true.into();
    let compared = build(&root, &members).expect("the comparison alone");
    assert!(!compared.qualified, "{compared:?}");
    assert!(!out.join(LEDGER_RECLAIM_BUILD_FILE).exists());
    members["compare"] = false.into();

    let out = parent.path().join("whole");
    members["out_dir"] = serde_json::json!(out);
    build(&root, &members).expect("a new database");
    members["compare"] = true.into();
    let new = out.join(DATABASE_FILE);
    let whole = fs::read(&new).expect("the new file");
    // Two numbers of a SQLite file's first page: how many of its pages are free, which only a check of
    // the pages and a write look at, and the one left to whoever uses the file.
    for (at, check, count) in [(39, "structure_sound", 2), (71, "file_same", 1)] {
        let mut changed = whole.clone();
        changed[at] = changed[at].wrapping_add(1);
        fs::write(&new, &changed).expect("change it");
        let refusal = build(&root, &members).expect_err("it is not the one that passed");
        assert_eq!(failed(&refusal), mismatch(check, count), "{refusal}");
    }
    fs::write(&new, &whole).expect("as it was");
    build(&root, &members).expect("the one that passed");
}

#[test]
fn r4_h8_a_root_that_keeps_everything_now_is_told_first_and_nothing_is_written() {
    let root = root_of_five_starts();
    let out = TempDir::new().expect("an empty folder");
    let (_folder, members) = planned(&root, out.path());
    let dump = root.path().join(LEDGER_DUMP_FILE_NAME);
    fs::write(&dump, "").expect("a dump an earlier Runtime left");
    let mut told = None;
    let refusal = RuntimeHost::ledger_reclaim_build(
        config(&root),
        &asked(&members).expect("a whole request"),
        |_| false,
        |judged| told = Some(*judged),
    )
    .expect_err("nothing of the plan goes");
    let told = told.expect("what of the plan goes now");
    assert!(told.planned_records > 0);
    assert_eq!((told.now_records, told.start_line.sequence), (0, 1));
    assert!(told.start_line.dump_waits);
    let (code, operation, _) = shape(&refusal);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("ledger_reclaim_shortfall", Some("ledger_reclaim_build")),
        "{refusal}"
    );
    for (name, value) in [
        ("count", 0),
        ("limit_count", told.least_records),
        ("ledger_sequence", 1),
    ] {
        assert_eq!(
            refusal.outcome().value(name),
            Some(&serde_json::json!(value))
        );
    }
    assert!(
        refusal.to_string().contains("dump_waits=true"),
        "the developer line says what keeps them: {refusal}"
    );
    assert!(empty(out.path()), "no file was begun");

    fs::remove_file(&dump).expect("the next start took it");
    build(&root, &members).expect("the same request, and the folder is still empty");
}

#[test]
fn r4_h9_from_the_watermark_on_the_new_database_tells_the_facts_the_old_one_told() {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    // A reading that ends and whose `fact.invalidated` is written at once. Nothing is published between
    // what ended it and that, so a start looks at nothing there. The step goes, and with it a replaced
    // reading of another key and the one before it of its own: on the new database a start looks at the
    // last publication there is before that `fact.invalidated`, which is the ended reading itself.
    let theta = ["env.theta"];
    let mut gone = vec![published(&fixture, 11, one, &theta, "theta-0", Vec::new())];
    let over = published(&fixture, 13, one, &theta, "theta-1", ends());
    gone.push(published(
        &fixture,
        15,
        two,
        &["env.gamma"],
        "gamma-0",
        Vec::new(),
    ));
    gone.push(fixture.step_finished(16, one.1).sequence());
    fixture.persist_pending(17, &theta);
    // A snapshot published, replaced and published again: the mark keeps the first publication, which
    // then stands right before the last one of its snapshot.
    let marked = published(&fixture, 20, one, &["env.alpha"], "seed", Vec::new());
    gone.push(published(
        &fixture,
        30,
        one,
        &["env.alpha"],
        "other",
        Vec::new(),
    ));
    published(&fixture, 40, one, &["env.alpha"], "seed", Vec::new());
    // A new reading between what ended the old one and its `fact.invalidated`, and a step of another
    // application between those two.
    gone.push(published(
        &fixture,
        50,
        one,
        &["env.beta"],
        "beta-1",
        ends(),
    ));
    gone.push(fixture.step_finished(60, one.1).sequence());
    published(&fixture, 70, one, &["env.beta"], "beta-2", Vec::new());
    gone.push(fixture.step_finished(80, two.1).sequence());
    fixture.persist_pending(90, &["env.beta"]);
    // A step ends one reading and adjusts another, and two readings of a third key, which a later one
    // replaces, come after it: one before the `fact.invalidated` of the first, which a start looks at,
    // and one before that of the adjusted reading, where a start looks at none.
    let keys = ["resource.zeta"];
    let adjusted = published(&fixture, 91, one, &keys, "zeta", Vec::new());
    published(&fixture, 92, one, &["env.epsilon"], "epsilon", ends());
    let step = fixture.step_finished(93, one.1).sequence();
    let looked_at = published(&fixture, 94, two, &["env.gamma"], "gamma-a", Vec::new());
    fixture.persist_pending(95, &["env.epsilon"]);
    let passed_over = published(&fixture, 96, two, &["env.gamma"], "gamma-b", Vec::new());
    fixture.invalidate_adjusted(97, ONE, keys[0], adjusted, step);
    gone.extend([step, passed_over]);
    // A reading of the other application, which ends after the watermark.
    published(&fixture, 98, two, &["env.gamma"], "gamma-1", ends());
    // And another new reading, at the watermark: the `fact.invalidated` of the old one comes after it.
    gone.push(published(
        &fixture,
        100,
        one,
        &["env.delta"],
        "delta-1",
        ends(),
    ));
    gone.push(fixture.step_finished(110, one.1).sequence());
    let kept_from = published(&fixture, 120, one, &["env.delta"], "delta-2", Vec::new());
    fixture.step_finished(300, two.1);
    fixture.persist_pending(310, &["env.delta", "env.gamma"]);
    let written = published(&fixture, 330, two, &["env.gamma"], "gamma-2", Vec::new());
    let root = fixture.closed();
    // The start line of a ledger lies after what ran before its latest starts.
    let instance = instance_id();
    five_starts_on(&root, instance);

    // The rehearsal: the start of a Runtime on a copy says what it read, that publication among it.
    let desk = TempDir::new().expect("a folder for the list and the log");
    let start_read_log = desk.path().join("start-reads.bits");
    let (host, _copy) = rehearsed(&root, instance, Some(&start_read_log));
    host.expect("a start that says what it read")
        .close()
        .expect("and its close");
    let rehearsal = sequences(&fs::read(&start_read_log).expect("what it read"));
    assert!(rehearsal.contains(&looked_at), "{rehearsal:?}");

    // Every position through what was written above; and after it those of the fact records of the
    // Runtimes, where alone an answer changes: no reading active from there on lists what ends it.
    let source = Fixture::on(root);
    let mut positions = (kept_from..=written).collect::<Vec<_>>();
    for event_type in [EventType::FactPublished, EventType::FactInvalidated] {
        let later = source
            .ledger
            .query(EventQuery {
                event_type: Some(event_type),
                from_sequence: Some(written + 1),
                ..EventQuery::default()
            })
            .expect("the later fact records");
        positions.extend(later.iter().map(|event| event.sequence()));
    }
    assert!(
        positions.len() as u64 > written - kept_from + 1,
        "the Runtimes published facts too"
    );
    let told_by = |fixture: &Fixture| {
        positions
            .iter()
            .map(|position| {
                told(fixture, *position)
                    .unwrap_or_else(|error| panic!("the facts at {position}: {error:?}"))
            })
            .collect::<Vec<_>>()
    };
    let before = told_by(&source);
    let (load, read) = loaded_reading(&source);
    assert!(
        read.contains(&looked_at) && gone.iter().all(|sequence| !read.contains(sequence)),
        "what the start read of {gone:?} and of {looked_at}: {read:?}"
    );
    assert!(
        load.active
            .iter()
            .all(|active| active.record.key != theta[0]),
        "the reading that ended is over: {load:?}"
    );
    let at_the_watermark = ["seed", "beta-2", "delta-2", "gamma-1"];
    assert_eq!(snapshots(&source, kept_from), at_the_watermark);
    let head = source.ledger.latest_sequence().expect("the head");
    let at_the_head = told(&source, head).expect("the facts at the head");
    assert!(
        load.active
            .iter()
            .map(|active| &active.record)
            .eq(&at_the_head),
        "a start has what the head tells: {load:?}"
    );
    let root = source.closed();

    let list = desk.path().join("holds.json");
    let exported = LedgerHoldsFile::new(vec![LedgerHold {
        name: "one-fact".to_owned(),
        held: LedgerHeld::Range {
            instance_id: None,
            from_sequence: marked,
            to_sequence: marked,
            from_unix_ms: 1,
            to_unix_ms: 1,
        },
        reason: LedgerHoldReason::new("fixture").expect("a reason"),
        marked_by: "lab".to_owned(),
        marked_at_unix_ms: 1,
    }]);
    fs::write(
        &list,
        serde_json::to_vec(&exported).expect("the exported list"),
    )
    .expect("the list of holds");
    let folder = TempDir::new().expect("an empty folder");
    let mut of_plan = super::before(folder.path(), BASE_MS + 200);
    of_plan["holds_file"] = serde_json::json!(list);
    let planned = plan(&root, of_plan).expect("a plan");
    let written_plan = stored(folder.path());
    assert_eq!(
        written_plan["plan"]["fact_watermark"],
        serde_json::json!(kept_from)
    );
    assert_eq!(
        goes(folder.path()),
        gone,
        "neither the marked one nor the one a start looks at is among them"
    );
    let for_the_start = written_plan["plan"]["kept"]
        .as_array()
        .expect("what each rule keeps")
        .iter()
        .filter(|kept| kept["rule"] == "looked_at_by_start")
        .map(|kept| kept["kept"]["records"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        for_the_start,
        [serde_json::json!(1)],
        "that one stays by that rule alone: {written_plan}"
    );

    let out = TempDir::new().expect("an empty folder");
    let members = serde_json::json!({
        "plan_dir": folder.path(),
        "plan_sha256": planned.plan_sha256,
        "out_dir": out.path(),
        "no_frames_in": FRAME_FOLDERS,
        "holds_file": list,
        "start_read_log": start_read_log,
    });
    let receipt = build(&root, &members).expect("the start read none of what is gone");
    assert!(
        receipt.qualified
            && receipt
                .checks
                .contains(&LedgerReclaimCheck::StartReadsPresent),
        "{receipt:?}"
    );
    assert_eq!(receipt.removed.records, gone.len() as u64);
    assert_eq!(
        [looked_at, passed_over].map(|sequence| rows_of(root.path(), out.path(), sequence)),
        [1, 0],
        "of the two readings of the third key the one a start looks at is there"
    );

    // In the place of the old one, with the key and everything else of its root.
    let place = TempDir::new().expect("a root of its own");
    write_files(place.path(), files(root.path()));
    fs::copy(
        out.path().join(DATABASE_FILE),
        place.path().join(DATABASE_FILE),
    )
    .expect("put it in place");
    let rebuilt = Fixture::on(place);
    assert_eq!(
        rebuilt.ledger.facts_kept_from().expect("its state"),
        Some(kept_from)
    );
    assert_eq!(snapshots(&rebuilt, kept_from), at_the_watermark);
    let after = told_by(&rebuilt);
    for ((position, before), after) in positions.iter().zip(&before).zip(&after) {
        assert_eq!(after, before, "at {position}");
    }
    // And so does a start, which has no step here to look for a newer reading after: it looks at the last
    // publication before each `fact.invalidated` that is there. Of the reading that ended at once that is
    // the very one that ended, and it stays over.
    let (reloaded, read_again) = loaded_reading(&rebuilt);
    assert_eq!(reloaded, load);
    assert!(
        read_again.contains(&over) && !read.contains(&over),
        "the new database's start alone looks at {over}: {read_again:?} and before {read:?}"
    );
    let refused = told(&rebuilt, kept_from - 1).expect_err("before the watermark nothing is told");
    assert_eq!(refused.code(), "fact_history_reclaimed");
    rebuilt.ledger.close().expect("close the new ledger");
}

#[test]
fn r4_h6_what_a_start_reads_is_told_when_asked_and_is_none_of_what_goes() {
    let instance = instance_id();
    let root = root_of_five_starts_with(instance);
    let out = TempDir::new().expect("an empty folder");
    let (folder, mut members) = planned(&root, out.path());
    let desk = TempDir::new().expect("a folder for the log");
    let (host, _copy) = rehearsed(&root, instance, None);
    host.expect("a start without the key")
        .close()
        .expect("and its close");
    assert!(empty(desk.path()), "without the key nothing is written");

    let missing = desk.path().join("missing").join("start-reads.bits");
    let (refused_start, _copy) = rehearsed(&root, instance, Some(&missing));
    let refusal = refused_start
        .err()
        .expect("a rehearsal without its log has shown nothing");
    assert_eq!(refusal.code(), "ledger_start_reads_write_failed");

    let path = desk.path().join("start-reads.bits");
    let (host, _copy) = rehearsed(&root, instance, Some(&path));
    let host = host.expect("a start that says what it read");
    let at_start = fs::read(&path).expect("written before the start returned");
    assert!(at_start.iter().any(|byte| *byte != 0));
    host.close().expect("the close");
    let mut read = fs::read(&path).expect("written again at the close");
    assert!(
        read.len() >= at_start.len()
            && at_start
                .iter()
                .zip(&read)
                .all(|(start, close)| start & close == *start),
        "the close only adds to it"
    );
    assert_eq!(files(desk.path()).len(), 1, "nothing half written is left");

    members["start_read_log"] = serde_json::json!(path);
    let receipt = build(&root, &members).expect("the start reads none of what goes");
    assert!(
        receipt
            .checks
            .contains(&LedgerReclaimCheck::StartReadsPresent)
    );
    // The same log with one record more, which is gone.
    let at = usize::try_from(goes(folder.path())[0] - 1).expect("a small ledger");
    read[at / 8] |= 1 << (at % 8);
    fs::write(&path, &read).expect("another log");
    members["compare"] = true.into();
    let refusal = build(&root, &members).expect_err("the start needs what is gone");
    let (code, operation, _) = shape(&refusal);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        (
            "ledger_reclaim_build_mismatch",
            Some("ledger_reclaim_compare")
        ),
        "{refusal}"
    );
    assert_eq!(
        refusal
            .outcome()
            .value("name")
            .and_then(serde_json::Value::as_str),
        Some("start_reads_present")
    );
    let told = refusal.to_string();
    assert!(
        told.contains(" records=1 types=") && told.contains("the same request with compare"),
        "the developer line says which types, and how to look again: {told}"
    );
}
