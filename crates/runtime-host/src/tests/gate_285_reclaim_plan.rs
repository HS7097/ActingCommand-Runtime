// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-maintenance reclaim-plan` (Workflow #285 R1; `contracts/ledger-maintenance.md`, "What a
//! reclaim would let go"), through `RuntimeHost::ledger_reclaim_plan` on roots real Runtimes wrote.
//! - r1_h1: a stopped root gives the same three files twice, the start line's four places are all
//!   known, something goes, and no file of the root changes but the owner journal. SQLite's own `-wal`
//!   and `-shm` come and go beside the database of a stopped root and are not compared.
//! - r1_h2: a copy whose writer record says that the writer is at work is refused without its mark;
//!   with it the plan is the one of the root it was taken of, no file of the copy changes, and a mark
//!   that does not match the copy or the list of its files is refused.
//! - r1_h3: the folder of the answer is an empty one outside the state root.
//! - r1_h4: a request that cannot be carried out is refused with the member that is wrong.
//! - r1_h5: a plan that was stopped says so, writes none of its files and gives the root back; and a
//!   running Runtime refuses it.
//! - r1_h6: a copy whose write-ahead log was not merged, as one taken of a running Runtime's root is,
//!   gives the plan of the same copy once the log is merged, every time, and neither its database file
//!   nor its log changes.
//! - r1_h7: a plan that is given no frame of a frame folder is refused unless the request says that the
//!   folder holds none, and so is one that is given some where it says so; the plan says how many files
//!   it was given.
//! - r1_h8: a dump an earlier Runtime left in the root lets nothing go.

use super::gate_ln_verify::{OWNER_JOURNAL, closed_root, files, shape};
use super::*;
use crate::{
    LedgerMaintenanceFailure, LedgerReclaimPlanReceipt, LedgerReclaimPlanRequest,
    LedgerReclaimProgress,
};
use actingcommand_ledger::LEDGER_DUMP_FILE_NAME;
use actingcommand_runtime_database::{DATABASE_FILE, DatabaseLocation, RuntimeDatabase, digest};

// Workflow #285 R4: `ledger-maintenance reclaim-build`, by the plans of such roots.
#[path = "gate_285_reclaim_build.rs"]
mod gate_285_reclaim_build;

const SCHEMA: &str = "actingcommand.ledger-reclaim-plan-request.v1";
const PLAN_FILES: [&str; 3] = ["plan.bits", "plan.json", "plan.md"];
/// Both frame folders: no frame was ever captured on most of these roots.
const FRAME_FOLDERS: [&str; 2] = ["artifacts", "kept"];
const COPIED_AT_MS: u64 = 1_752_147_200_000;

/// The request file `members` are, with the schema, read as actingd reads it.
fn request(
    members: serde_json::Value,
) -> Result<LedgerReclaimPlanRequest, LedgerMaintenanceFailure> {
    let desk = TempDir::new().expect("a folder for the request");
    let mut file = serde_json::json!({ "schema": SCHEMA });
    for (name, value) in members.as_object().expect("the request's members") {
        file[name] = value.clone();
    }
    let path = desk.path().join("request.json");
    fs::write(&path, file.to_string()).expect("write the request");
    LedgerReclaimPlanRequest::read(&path)
}

/// The time of the newest record of `root`, as a plan gives it.
fn newest(root: &TempDir) -> u64 {
    let out = TempDir::new().expect("an empty folder");
    plan(root, by_profile(out.path())).expect("a plan by the profile");
    stored(out.path())["plan"]["head_unix_ms"]
        .as_u64()
        .expect("the newest record's time")
}

/// A request by a profile, of a root without frames.
fn by_profile(out: &Path) -> serde_json::Value {
    serde_json::json!({
        "out_dir": out,
        "profile": "developer",
        "no_frames_in": FRAME_FOLDERS,
    })
}

/// A request whose three cutoffs are all `before`, of a root without frames.
fn before(out: &Path, before: u64) -> serde_json::Value {
    serde_json::json!({
        "out_dir": out,
        "observations_before_unix_ms": before,
        "steps_before_unix_ms": before,
        "evidence_before_unix_ms": before,
        "no_frames_in": FRAME_FOLDERS,
    })
}

/// The write-ahead log of the state database in `root`.
fn log(root: &Path) -> PathBuf {
    root.join(format!("{DATABASE_FILE}-wal"))
}

fn write_files(root: &Path, files: BTreeMap<PathBuf, Vec<u8>>) {
    for (path, bytes) in files {
        let target = root.join(path);
        fs::create_dir_all(target.parent().expect("a file's folder")).expect("the copy's folder");
        fs::write(target, bytes).expect("copy a file");
    }
}

/// A copy of the files of the closed `root`, whose writer record says that its writer is at work, as
/// the one of a Runtime that runs does.
fn copied(root: &TempDir) -> TempDir {
    assert_eq!(
        fs::metadata(log(root.path())).map_or(0, |log| log.len()),
        0,
        "a closed root's log holds nothing, so its files are copied without it"
    );
    let copy = TempDir::new().expect("the copy's root");
    write_files(copy.path(), files(root.path()));
    let writer = copy.path().join("ledger").join("writer.lock");
    let record = fs::read_to_string(&writer).expect("the writer record");
    let mut record: serde_json::Value =
        serde_json::from_str(record.lines().last().expect("a writer record"))
            .expect("the last writer record");
    assert_eq!(record["active"], false);
    record["active"] = true.into();
    record["closed_at_unix_ms"] = serde_json::Value::Null;
    fs::write(&writer, format!("{record}\n")).expect("a writer at work");
    copy
}

/// The mark of the copy at `copy`, which names the files of its database as they are and `list`, the
/// list of its frames' files.
fn mark(copy: &Path, list: &str) -> serde_json::Value {
    let mut files = Vec::new();
    for file in [copy.join(DATABASE_FILE), log(copy)] {
        let byte_count = fs::metadata(&file).map_or(0, |file| file.len());
        if byte_count > 0 {
            let name = file.file_name().and_then(|name| name.to_str());
            files.push(serde_json::json!({
                "relative_path": name.expect("a file's name"),
                "byte_count": byte_count,
                "sha256": format!("sha256:{}", "0".repeat(64)),
            }));
        }
    }
    serde_json::json!({
        "schema": "actingcommand.ledger-copy.v1",
        "source": "fixture",
        "copied_at_unix_ms": COPIED_AT_MS,
        "files": files,
        "files_list": {
            "byte_count": list.len(),
            "sha256": digest(list.as_bytes()),
        },
    })
}

fn put(copy: &Path, mark: &serde_json::Value) {
    fs::write(copy.join("ledger-copy.json"), mark.to_string()).expect("mark the copy");
}

/// The files of the two frame folders of `root`, as whoever copies a root lists them.
fn listing(root: &Path) -> String {
    files(root)
        .keys()
        .filter(|path| FRAME_FOLDERS.iter().any(|folder| path.starts_with(folder)))
        .map(|path| format!("{}\n", path.display()))
        .collect()
}

fn plan(
    root: &TempDir,
    members: serde_json::Value,
) -> Result<LedgerReclaimPlanReceipt, LedgerMaintenanceFailure> {
    looked_at(root, members, |_| false)
}

fn looked_at(
    root: &TempDir,
    members: serde_json::Value,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimPlanReceipt, LedgerMaintenanceFailure> {
    RuntimeHost::ledger_reclaim_plan(config(root), &request(members)?, look)
}

/// `plan.json` of `out`.
fn stored(out: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(out.join("plan.json")).expect("plan.json"))
        .expect("plan.json is JSON")
}

/// The member a refusal is about, with its code.
fn refused(failure: &LedgerMaintenanceFailure) -> (String, Option<String>) {
    let (code, _, _) = shape(failure);
    let member = failure
        .outcome()
        .value("field")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    (code, member)
}

fn arguments(member: &str) -> (String, Option<String>) {
    (
        "maintenance_arguments_invalid".to_owned(),
        Some(member.to_owned()),
    )
}

fn empty(folder: &Path) -> bool {
    fs::read_dir(folder).expect("the folder").next().is_none()
}

fn started(root: &TempDir, instance: InstanceId) -> RuntimeHost {
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(
            "node.a",
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

/// A root five Runtimes ran on in turn: the first published one fact four times, and the last sealed
/// its facts into the ledger. A start may still settle what the two before it left and began on, so the
/// first one's records lie before every place it reads back to.
fn root_of_five_starts() -> TempDir {
    root_of_five_starts_with(instance_id())
}

/// The same, of Runtimes with the instance `instance`.
fn root_of_five_starts_with(instance: InstanceId) -> TempDir {
    let root = TempDir::new().expect("tempdir");
    five_starts_on(&root, instance);
    root
}

/// The same five on `root`, which may have a history of its own before them.
fn five_starts_on(root: &TempDir, instance: InstanceId) {
    let host = started(root, instance);
    for observation in 1..=4_u64 {
        host.publish_fact(FactRecord {
            scope: FactScope::Server {
                server_id: "fixture-server".to_owned(),
            },
            key: "env.reclaim_fixture".to_owned(),
            content: FactContent::Inline {
                value: ContractFactValue::Boolean(true),
            },
            observed_at_unix_ms: 1_000 * observation,
            expires_at_unix_ms: None,
            ttl_policy: None,
            confidence_milli: 1_000,
            source_detector: "detector.fixture".to_owned(),
            source_snapshot_id: format!("snapshot:reclaim-{observation}"),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: "a".repeat(64),
            invalidate_on: Vec::new(),
        })
        .expect("publish a fact");
    }
    host.close().expect("close the first Runtime");
    for _ in 0..3 {
        started(root, instance)
            .close()
            .expect("close a Runtime between");
    }
    let host = started(root, instance);
    assert!(
        host.append_runtime_fact_snapshot_for_test()
            .expect("seal the facts"),
        "the start's own facts are sealed"
    );
    host.close().expect("close the last Runtime");
}

#[test]
fn r1_h1_a_stopped_root_gives_the_same_plan_twice_and_no_file_of_it_changes() {
    let root = root_of_five_starts();
    // Before the first plan, the one `newest` makes.
    let mut untouched = files(root.path());
    untouched.remove(Path::new(OWNER_JOURNAL));
    let now = newest(&root);
    let out = [(); 2].map(|()| TempDir::new().expect("an empty folder"));
    let receipts = out
        .each_ref()
        .map(|out| plan(&root, before(out.path(), now)).expect("a plan"));
    let mut after = files(root.path());
    after.remove(Path::new(OWNER_JOURNAL));
    assert_eq!(after, untouched, "no other file changes or appears");

    let [first, second] = out.each_ref().map(|out| files(out.path()));
    assert_eq!(first, second, "the same bytes");
    assert_eq!(
        first.keys().map(PathBuf::as_path).collect::<Vec<_>>(),
        PLAN_FILES.map(Path::new)
    );
    let receipt = &receipts[0];
    assert_eq!(receipt.status, "reclaim-plan-sqlite");
    assert!(!receipt.activated);
    assert_eq!(receipt.copied_at_unix_ms, None);
    assert_eq!(receipt.plan_sha256, receipts[1].plan_sha256);

    let stored = stored(out[0].path());
    assert_eq!(stored["plan_sha256"], receipt.plan_sha256.as_str());
    assert_eq!(stored["plan"]["head_sequence"], receipt.head_sequence);
    let line = &stored["plan"]["start_line"];
    for place in [
        "owner_epochs",
        "contained_settlement",
        "planning_checkpoint",
        "fact_snapshot",
    ] {
        assert!(line[place].as_u64() >= Some(2), "{place}: {line}");
    }
    assert_eq!(line["frame_index_whole"], true);
    assert_eq!(line["sequence"], receipt.start_line_sequence);
    // The three observations of the fact the last one replaced are among what goes, and not the last.
    let facts = stored["plan"]["kinds"]
        .as_array()
        .expect("the kinds")
        .iter()
        .find(|kind| kind["event_type"] == "fact.published")
        .expect("the fact's records");
    let (total, goes) = (
        facts["total"]["records"].as_u64().expect("how many"),
        facts["remove"]["records"].as_u64().expect("how many go"),
    );
    assert!((3..total).contains(&goes), "{facts}");
    assert!(receipt.remove.records >= goes, "{receipt:?}");
}

#[test]
fn r1_h2_a_marked_copy_is_planned_without_asking_its_writer() {
    let root = closed_root();
    let now = newest(&root);
    let copy = copied(&root);
    let desk = TempDir::new().expect("a folder for the list");
    let list = desk.path().join("files.txt");
    let listed = listing(root.path());
    fs::write(&list, &listed).expect("the list of its files");
    let asked = |out: &Path, list: Option<&Path>| {
        let mut members = before(out, now);
        if let Some(list) = list {
            members["files_list"] = serde_json::json!(list);
        }
        plan(&copy, members)
    };
    let out = TempDir::new().expect("an empty folder");
    let without = asked(out.path(), None).expect_err("nothing says that it is a copy");
    assert_eq!(refused(&without).0, "source_writer_not_closed");

    let invalid = |member: &str| {
        (
            "ledger_copy_record_invalid".to_owned(),
            Some(member.to_owned()),
        )
    };
    let whole = mark(copy.path(), &listed);
    let with = |name: &str, value: serde_json::Value| {
        let mut mark = whole.clone();
        mark[name] = value;
        mark
    };
    let mut of_another_length = whole["files"].clone();
    of_another_length[0]["byte_count"] = 1.into();
    let of_another_list = mark(copy.path(), "another list")["files_list"].clone();
    // Since R4 the mark says which list was made with the copy, or it is no mark.
    let mut of_no_list = whole.clone();
    of_no_list
        .as_object_mut()
        .expect("the mark's members")
        .remove("files_list");
    for (wrong, member) in [
        (with("files", of_another_length), "/files"),
        (with("fixture", 1.into()), ""),
        (
            with("source_head_sequence", 1.into()),
            "/source_head_sequence",
        ),
        (with("files_list", of_another_list), "/files_list"),
        (of_no_list, ""),
    ] {
        put(copy.path(), &wrong);
        let refusal = asked(out.path(), Some(&list)).expect_err("the mark is not this copy's");
        assert_eq!(refused(&refusal), invalid(member), "{refusal}");
    }

    put(copy.path(), &whole);
    let unlisted = asked(out.path(), None).expect_err("the frames of a copy have to be listed");
    assert_eq!(refused(&unlisted), arguments("/files_list"));
    assert!(empty(out.path()), "no refusal wrote anything");
    let before_plan = files(copy.path());
    let receipt = asked(out.path(), Some(&list)).expect("a marked copy is planned");
    assert_eq!(receipt.copied_at_unix_ms, Some(COPIED_AT_MS));
    assert_eq!(
        files(copy.path()),
        before_plan,
        "no file changes or appears, the owner journal neither"
    );

    let of_root = TempDir::new().expect("an empty folder");
    plan(&root, before(of_root.path(), now)).expect("the plan of the root itself");
    assert_eq!(files(out.path()), files(of_root.path()));
}

#[test]
fn r1_h3_the_answer_goes_into_an_empty_folder_outside_the_root() {
    let root = closed_root();
    let desk = TempDir::new().expect("a folder");
    let members = by_profile;

    fs::write(desk.path().join("notes.txt"), "kept").expect("a file in the way");
    let before_refusals = files(desk.path());
    let refusal = plan(&root, members(desk.path())).expect_err("the folder is not empty");
    assert_eq!(refused(&refusal), arguments("/out_dir"));
    assert_eq!(files(desk.path()), before_refusals);

    let untouched = files(root.path());
    let refusal =
        plan(&root, members(&root.path().join("plans"))).expect_err("the folder is in the root");
    assert_eq!(refused(&refusal).0, "maintenance_paths_overlap");
    assert_eq!(files(root.path()), untouched, "not even the owner journal");

    // A folder that is not there yet is made, and the look-backs of the profile let nothing of a root
    // of today go.
    let out = desk.path().join("plan");
    let receipt = plan(&root, members(&out)).expect("a plan by the profile");
    assert_eq!(
        files(&out).keys().map(PathBuf::as_path).collect::<Vec<_>>(),
        PLAN_FILES.map(Path::new)
    );
    assert_eq!(receipt.remove.records, 0);
    let refusal = plan(&root, members(&out)).expect_err("the folder holds a plan");
    assert_eq!(refused(&refusal), arguments("/out_dir"));
}

#[test]
fn r1_h4_a_wrong_request_is_refused_with_its_member() {
    let out = TempDir::new().expect("an empty folder");
    let whole = by_profile(out.path());
    let with = |name: &str, value: serde_json::Value| {
        let mut members = whole.clone();
        members[name] = value;
        members
    };
    let mut two_cutoffs = before(out.path(), 1);
    two_cutoffs
        .as_object_mut()
        .expect("the members")
        .remove("evidence_before_unix_ms");
    let cutoffs = |observations: u64, steps: u64, evidence: u64| {
        let mut members = before(out.path(), observations);
        members["steps_before_unix_ms"] = steps.into();
        members["evidence_before_unix_ms"] = evidence.into();
        members
    };
    for (members, member) in [
        (with("delete", true.into()), ""),
        (with("profile", "fixture".into()), ""),
        (with("no_frames_in", serde_json::json!(["fixture"])), ""),
        (cutoffs(3, 1, 2), "/evidence_before_unix_ms"),
        (cutoffs(1, 2, 2), "/steps_before_unix_ms"),
        (with("schema", "fixture".into()), "/schema"),
        (with("steps_before_unix_ms", 1.into()), "/profile"),
        (two_cutoffs, "/profile"),
        (serde_json::json!({ "out_dir": out.path() }), "/profile"),
        (
            with("progress_interval_ms", 0.into()),
            "/progress_interval_ms",
        ),
        (
            with("progress_interval_ms", 3_600_001.into()),
            "/progress_interval_ms",
        ),
    ] {
        let refusal = request(members.clone()).expect_err("a wrong request");
        assert_eq!(refused(&refusal), arguments(member), "{members}");
    }
    let missing = LedgerReclaimPlanRequest::read(&out.path().join("request.json"))
        .expect_err("there is no such file");
    assert_eq!(refused(&missing), arguments(""));
    assert_eq!(
        request(whole.clone())
            .expect("a whole request")
            .progress_interval_ms(),
        30_000
    );
    assert_eq!(
        request(with("progress_interval_ms", 1_000.into()))
            .expect("a shorter interval")
            .progress_interval_ms(),
        1_000
    );

    // What only the ledger tells.
    let root = closed_root();
    let now = newest(&root);
    for (members, member) in [
        (cutoffs(now + 1, now, now), "/observations_before_unix_ms"),
        (with("files_list", "files.txt".into()), "/files_list"),
    ] {
        let refusal = plan(&root, members.clone()).expect_err("not for this root");
        assert_eq!(refused(&refusal), arguments(member), "{members}");
    }
    assert!(empty(out.path()), "no refusal wrote anything");
}

#[test]
fn r1_h5_a_stopped_plan_says_so_and_a_running_runtime_refuses_it() {
    let root = TempDir::new().expect("tempdir");
    let out = TempDir::new().expect("an empty folder");
    let members = || by_profile(out.path());
    let host = started(&root, instance_id());
    let refusal = plan(&root, members()).expect_err("the Runtime holds the root");
    let (code, operation, _) = shape(&refusal);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("owner_conflict", Some("acquire_owner_file"))
    );
    host.close().expect("the Runtime closes as usual");

    let refusal = looked_at(&root, members(), |_| true).expect_err("the plan was stopped");
    let (code, operation, _) = shape(&refusal);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("maintenance_check_interrupted", Some("ledger_reclaim_plan")),
        "{refusal}"
    );
    assert!(empty(out.path()), "none of its files was written");
    plan(&root, members()).expect("the root was given back");
}

#[test]
fn r1_h6_a_copy_whose_log_was_not_merged_gives_the_plan_of_the_merged_one() {
    let root = root_of_five_starts();
    let now = newest(&root);
    // What a running Runtime committed last is in the write-ahead log alone. Here that is one change a
    // plan shows: the first record of a fact is at Warning.
    let merged = copied(&root);
    let database =
        RuntimeDatabase::open_existing(merged.path(), false).expect("the state database");
    database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the state database's connection")
        .execute_batch(
            "UPDATE ledger_events SET severity='warning' WHERE sequence=(SELECT MIN(sequence) FROM ledger_events WHERE event_type='fact.published')",
        )
        .expect("change one record");
    let copy = TempDir::new().expect("the copy's root");
    write_files(copy.path(), files(merged.path()));
    let committed = fs::read(log(merged.path())).expect("the log in use");
    fs::write(log(copy.path()), committed).expect("copy the log");
    // The last connection merges the log as it closes.
    drop(database);
    let log_bytes = |root: &TempDir| fs::metadata(log(root.path())).map_or(0, |log| log.len());
    assert_eq!(log_bytes(&merged), 0, "the log was merged");
    assert!(log_bytes(&copy) > 0, "the copy's log was not");

    let desk = TempDir::new().expect("a folder for the list");
    let list = desk.path().join("files.txt");
    let listed = listing(root.path());
    fs::write(&list, &listed).expect("the list of its files");
    let planned = |copy: &TempDir| {
        let out = TempDir::new().expect("an empty folder");
        let mut members = before(out.path(), now);
        members["files_list"] = serde_json::json!(list);
        plan(copy, members).expect("a marked copy is planned");
        out
    };
    put(merged.path(), &mark(merged.path(), &listed));
    put(copy.path(), &mark(copy.path(), &listed));
    let untouched = files(copy.path());
    let untouched_log = fs::read(log(copy.path())).expect("the copy's log");
    // The mark is the same for both: the second plan would be refused if the first had changed a length.
    let outs = [planned(&copy), planned(&copy), planned(&merged)];
    assert!(
        files(copy.path()) == untouched,
        "no file changes or appears"
    );
    assert!(
        fs::read(log(copy.path())).expect("the copy's log") == untouched_log,
        "nor does the log, which is not merged by being read"
    );
    let [first, second, of_merged] = outs.each_ref().map(|out| files(out.path()));
    assert_eq!(first, second, "the same bytes");
    assert_eq!(first, of_merged, "the log was read with the file");

    // And what was in the log alone is in the plan: the root without it has no such record.
    let warned = |out: &TempDir| {
        stored(out.path())["plan"]["kinds"]
            .as_array()
            .expect("the kinds")
            .iter()
            .any(|kind| kind["event_type"] == "fact.published" && kind["warning"] == true)
    };
    let of_root = TempDir::new().expect("an empty folder");
    plan(&root, before(of_root.path(), now)).expect("the plan of the root itself");
    assert!(warned(&outs[0]) && !warned(&of_root));
}

#[test]
fn r1_h7_a_plan_given_no_frame_is_refused_unless_the_request_says_there_is_none() {
    let root = closed_root();
    let now = newest(&root);
    let out = TempDir::new().expect("an empty folder");
    let desk = TempDir::new().expect("a folder for the list");
    let list = desk.path().join("files.txt");
    let asked = |root: &TempDir, no_frames_in: &[&str], list: Option<&Path>| {
        let mut members = before(out.path(), now);
        members["no_frames_in"] = serde_json::json!(no_frames_in);
        if let Some(list) = list {
            members["files_list"] = serde_json::json!(list);
        }
        plan(root, members)
    };
    let refuses = |root: &TempDir, said: &[&str], list: Option<&Path>| {
        let refusal = asked(root, said, list).expect_err("the folders are not as the request says");
        assert_eq!(refused(&refusal), arguments("/no_frames_in"), "{said:?}");
        assert!(empty(out.path()), "no refusal wrote anything");
    };
    let frame = |number: u8| format!("artifact_{number:032x}.png");
    let live = Path::new("artifacts").join("0a").join(frame(1));
    let kept = Path::new("kept")
        .join("2026-01-02")
        .join("fixture")
        .join(format!("101112-131_{}", frame(2)));

    // A copy: its list is empty, names the frames of one folder, and names those of both.
    let copy = copied(&root);
    let lists = |files: &str| {
        fs::write(&list, files).expect("the list of the copy's files");
        put(copy.path(), &mark(copy.path(), files));
    };
    lists("\n");
    let not_both: [&[&str]; 3] = [&[], &["artifacts"], &["kept"]];
    for said in not_both {
        refuses(&copy, said, Some(&list));
    }
    lists(&kept.display().to_string());
    refuses(&copy, &[], Some(&list));
    lists(&format!(
        "{}\n{}\nkept/.moves\n",
        live.display(),
        kept.display()
    ));
    refuses(&copy, &["kept"], Some(&list));
    asked(&copy, &[], Some(&list)).expect("a copy with frames in both folders");
    assert_eq!(
        stored(out.path())["plan"]["stored_files"],
        serde_json::json!({
            "listed": 3,
            "live_frames": 1,
            "live_documents": 0,
            "kept_frames": 1,
            "unrecognized": 1,
        })
    );

    // A stopped root: neither folder is there, then the one with the live frames is missing, then none.
    let out = TempDir::new().expect("another empty folder");
    let asked = |said: &[&str]| {
        let mut members = before(out.path(), now);
        members["no_frames_in"] = serde_json::json!(said);
        plan(&root, members)
    };
    let store = |file: &Path| {
        let file = root.path().join(file);
        fs::create_dir_all(file.parent().expect("a frame's folder")).expect("the frame's folder");
        fs::write(file, b"fixture").expect("a frame's file");
    };
    let refuses = |said: &[&str]| {
        let refusal = asked(said).expect_err("the folders are not as the request says");
        assert_eq!(refused(&refusal), arguments("/no_frames_in"), "{said:?}");
    };
    refuses(&[]);
    store(&kept);
    refuses(&[]);
    store(&live);
    refuses(&FRAME_FOLDERS);
    asked(&[]).expect("a stopped root with frames in both folders");
    let counts = stored(out.path())["plan"]["stored_files"].clone();
    for folder in ["live_frames", "kept_frames"] {
        assert_eq!(counts[folder], 1, "{counts}");
    }
}

#[test]
fn r1_h8_a_dump_that_waits_for_the_next_start_lets_nothing_go() {
    let root = root_of_five_starts();
    let now = newest(&root);
    let asked = || {
        let out = TempDir::new().expect("an empty folder");
        plan(&root, before(out.path(), now)).expect("a plan");
        stored(out.path())["plan"].clone()
    };
    let without = asked();
    assert_eq!(without["start_line"]["dump_waits"], false);
    assert!(without["remove"]["records"].as_u64() > Some(0), "{without}");

    fs::write(root.path().join(LEDGER_DUMP_FILE_NAME), "").expect("a dump an earlier one left");
    let waiting = asked();
    assert_eq!(waiting["start_line"]["dump_waits"], true);
    assert_eq!(waiting["start_line"]["sequence"], 1);
    assert_eq!(waiting["remove"]["records"], 0);
}
