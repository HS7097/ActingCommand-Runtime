// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-maintenance reclaim-build` (Workflow #285 R4; `contracts/ledger-maintenance.md`, "A database
//! without the reclaimed records"), through `RuntimeHost::ledger_reclaim_build` on roots real Runtimes
//! wrote. What the writing and each check do on their own is the ledger's `gate_285_r4`.
//! - r4_h1: a stopped root gives a new database that passes, beside it `build.json`, whose record says
//!   which file it is of; no file of the root and not its log changes but the owner journal. Compared
//!   again it passes and nothing is written. A Runtime starts on it in the place of the old one, and
//!   what it then publishes is in it.
//! - r4_h2: a marked copy whose log was not merged, as one taken of a writer at work is, gives a new
//!   database with what is in the log alone; neither its file nor its log changes, and no owner journal
//!   appears in it.
//! - r4_h3: stopped in any part it leaves no `build.json`, and what it left is not taken for a database:
//!   neither compared nor written into again.
//! - r4_h4: what cannot be carried out is refused with the member that is wrong, a folder given no frame
//!   of among it, and a running Runtime refuses it.
//! - r4_h5: a record the plan let go stays when a person marked it after the plan, and so does everything
//!   the ledger came to have since; a mark from an exported list does the same.
//! - r4_h6: with `ledger_observer.start_read_log_path` a Runtime on a copy of the root writes which
//!   records it read, at the end of its start and with the same and more at the end of its close, without
//!   it nothing, and a start that cannot write it fails; what it read, the background check's reads
//!   aside, is none of what the plan lets go, and a log that names a record that is gone fails the
//!   comparison.
//! - r4_h7: the three checks of the files themselves, each against the one thing it is there for: an old
//!   database written to meanwhile, a new one whose pages do not fit together, and one changed in a byte
//!   nothing reads.

use super::super::gate_285_r6::{change, changed, lab};
use super::*;
use crate::{
    LEDGER_RECLAIM_BUILD_FILE, LedgerReclaimBuildReceipt, LedgerReclaimBuildRecord,
    LedgerReclaimBuildRequest, LedgerReclaimPass,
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
const CHECKS: [LedgerReclaimCheck; 12] = [
    LedgerReclaimCheck::SchemaSame,
    LedgerReclaimCheck::HeadSame,
    LedgerReclaimCheck::RecordsAccounted,
    LedgerReclaimCheck::RecordsSame,
    LedgerReclaimCheck::TablesSame,
    LedgerReclaimCheck::ReclaimedTold,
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
    RuntimeHost::ledger_reclaim_build(config(root), &asked(members)?, look)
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
    let bits = fs::read(folder.join("plan.bits")).expect("plan.bits");
    (0_u64..)
        .zip(
            bits.iter()
                .flat_map(|byte| (0..8).map(move |bit| byte & (1 << bit) != 0)),
        )
        .filter_map(|(at, set)| set.then_some(at + 1))
        .collect()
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

    // Compared again: nothing is written, and the same passes.
    let before_comparison = files(out.path());
    members["compare"] = true.into();
    let compared = build(&root, &members).expect("the two are as they were");
    assert_eq!(compared.status, "reclaim-compare-sqlite");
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
    const TALLIED: &str = "SELECT SUM(bytes) FROM ledger_usage_tally";
    let root = root_of_five_starts();
    let bytes = |root: &Path| {
        RuntimeDatabase::open_existing_unchecked(root)
            .expect("the state database")
            .connection(OPERATION)
            .expect("its connection")
            .query_row(TALLIED, [], |row| row.get::<_, i64>(0))
            .expect("what it counted")
    };
    let of_root = bytes(root.path());
    // A writer at work: what it committed last is in its log alone, and the copy is taken of both files
    // while it holds them open.
    let writing = copied(&root);
    let database =
        RuntimeDatabase::open_existing(writing.path(), false).expect("the state database");
    database
        .connection(OPERATION)
        .expect("the state database's connection")
        .execute_batch(
            "UPDATE ledger_usage_tally SET bytes=bytes+1 WHERE segment=0 AND event_type='fact.published' AND warning=0",
        )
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
        read_new(copy.path(), out.path(), TALLIED),
        of_root + 1,
        "what was in the log alone is in the new database"
    );
}

#[test]
fn r4_h3_a_stop_anywhere_leaves_no_word_that_the_database_may_be_used() {
    let root = root_of_five_starts();
    let parent = TempDir::new().expect("a folder for the answers");
    let (_folder, members) = planned(&root, parent.path());
    for pass in [
        LedgerReclaimPass::Copy,
        LedgerReclaimPass::Indexes,
        LedgerReclaimPass::Finish,
        LedgerReclaimPass::Compare,
        LedgerReclaimPass::Structure,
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

        // Neither is it compared, nor written over.
        let again = build(&root, &members).expect_err("the folder is not empty");
        assert_eq!(refused(&again), arguments("/out_dir"), "{again}");
        members["compare"] = true.into();
        let compared = build(&root, &members).expect_err("nothing says that it passed");
        assert_eq!(refused(&compared), arguments("/out_dir"), "{compared}");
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
    assert_ne!(marked, listed);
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
fn r4_h6_what_a_start_reads_is_told_when_asked_and_is_none_of_what_goes() {
    let instance = instance_id();
    let root = root_of_five_starts_with(instance);
    let out = TempDir::new().expect("an empty folder");
    let (folder, mut members) = planned(&root, out.path());
    let desk = TempDir::new().expect("a folder for the log");
    // A Runtime on a copy of the root, whose start authenticates the newest record alone: the whole of
    // so short a ledger would be its tail otherwise.
    let rehearsed = |log: Option<&Path>| {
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
    };
    let (host, _copy) = rehearsed(None);
    host.expect("a start without the key")
        .close()
        .expect("and its close");
    assert!(empty(desk.path()), "without the key nothing is written");

    let missing = desk.path().join("missing").join("start-reads.bits");
    let (refused_start, _copy) = rehearsed(Some(&missing));
    let refusal = refused_start
        .err()
        .expect("a rehearsal without its log has shown nothing");
    assert_eq!(refusal.code(), "ledger_start_reads_write_failed");

    let path = desk.path().join("start-reads.bits");
    let (host, _copy) = rehearsed(Some(&path));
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
}
