// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-maintenance reclaim-plan` (Workflow #285 R1; `contracts/ledger-maintenance.md`, "What a
//! reclaim would let go"), through `RuntimeHost::ledger_reclaim_plan` on roots real Runtimes wrote.
//! - r1_h1: a stopped root gives the same three files twice, the start line's four places are all
//!   known, something goes, and no file of the root changes but the owner journal.
//! - r1_h2: a copy whose writer record says that the writer is at work is refused without its mark;
//!   with it the plan is the one of the root it was taken of, no file of the copy changes, and a mark
//!   that does not match the copy is refused.
//! - r1_h3: the folder of the answer is an empty one outside the state root.
//! - r1_h4: a request that cannot be carried out is refused with the member that is wrong.
//! - r1_h5: a plan that was stopped says so, writes none of its files and gives the root back; and a
//!   running Runtime refuses it.

use super::gate_ln_verify::{OWNER_JOURNAL, closed_root, files, shape};
use super::*;
use crate::{
    LedgerMaintenanceFailure, LedgerReclaimPlanReceipt, LedgerReclaimPlanRequest,
    LedgerReclaimProgress,
};
use actingcommand_runtime_database::DATABASE_FILE;

const SCHEMA: &str = "actingcommand.ledger-reclaim-plan-request.v1";
const PLAN_FILES: [&str; 3] = ["plan.bits", "plan.json", "plan.md"];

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
    plan(
        root,
        serde_json::json!({ "out_dir": out.path(), "profile": "developer" }),
    )
    .expect("a plan by the profile");
    stored(out.path())["plan"]["head_unix_ms"]
        .as_u64()
        .expect("the newest record's time")
}

/// A request whose three cutoffs are all `before`.
fn before(out: &Path, before: u64) -> serde_json::Value {
    serde_json::json!({
        "out_dir": out,
        "observations_before_unix_ms": before,
        "steps_before_unix_ms": before,
        "evidence_before_unix_ms": before,
    })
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

/// A root five Runtimes ran on in turn: the first published one fact three times, and the last sealed
/// its facts into the ledger. A start may still settle what the two before it left and began on, so the
/// first one's records lie before every place it reads back to.
fn root_of_five_starts() -> TempDir {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = started(&root, instance);
    for observation in 1..=3_u64 {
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
        started(&root, instance)
            .close()
            .expect("close a Runtime between");
    }
    let host = started(&root, instance);
    assert!(
        host.append_runtime_fact_snapshot_for_test()
            .expect("seal the facts"),
        "the start's own facts are sealed"
    );
    host.close().expect("close the last Runtime");
    root
}

#[test]
fn r1_h1_a_stopped_root_gives_the_same_plan_twice_and_no_file_of_it_changes() {
    let root = root_of_five_starts();
    let now = newest(&root);
    let mut untouched = files(root.path());
    untouched.remove(Path::new(OWNER_JOURNAL));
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
    // The two observations of the fact the third one replaced are among what goes, and not the third.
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
    assert!((2..total).contains(&goes), "{facts}");
    assert!(receipt.remove.records >= goes, "{receipt:?}");
}

#[test]
fn r1_h2_a_marked_copy_is_planned_without_asking_its_writer() {
    let root = closed_root();
    let now = newest(&root);
    let log = root.path().join(format!("{DATABASE_FILE}-wal"));
    assert_eq!(
        fs::metadata(log).map_or(0, |log| log.len()),
        0,
        "a closed root's log holds nothing, so its files are copied without it"
    );
    // A copy of a root at work: its writer record says so.
    let copy = TempDir::new().expect("the copy's root");
    for (path, bytes) in files(root.path()) {
        let target = copy.path().join(path);
        fs::create_dir_all(target.parent().expect("a file's folder")).expect("the copy's folder");
        fs::write(target, bytes).expect("copy a file");
    }
    let writer = copy.path().join("ledger").join("writer.lock");
    let record = fs::read_to_string(&writer).expect("the writer record");
    let mut record: serde_json::Value =
        serde_json::from_str(record.lines().last().expect("a writer record"))
            .expect("the last writer record");
    assert_eq!(record["active"], false);
    record["active"] = true.into();
    record["closed_at_unix_ms"] = serde_json::Value::Null;
    fs::write(&writer, format!("{record}\n")).expect("a writer at work");

    let desk = TempDir::new().expect("a folder for the list");
    let list = desk.path().join("files.txt");
    fs::write(&list, "").expect("a list of no files");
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

    let length = fs::metadata(copy.path().join(DATABASE_FILE))
        .expect("the copy's database")
        .len();
    let mark = |length: u64| {
        serde_json::json!({
            "schema": "actingcommand.ledger-copy.v1",
            "source": "fixture",
            "copied_at_unix_ms": now,
            "files": [{
                "relative_path": DATABASE_FILE,
                "byte_count": length,
                "sha256": format!("sha256:{}", "0".repeat(64)),
            }],
        })
    };
    let put = |mark: &serde_json::Value| {
        fs::write(copy.path().join("ledger-copy.json"), mark.to_string()).expect("mark the copy");
    };
    let invalid = |member: &str| {
        (
            "ledger_copy_record_invalid".to_owned(),
            Some(member.to_owned()),
        )
    };
    let mut unknown = mark(length);
    unknown["fixture"] = 1.into();
    let mut another_head = mark(length);
    another_head["source_head_sequence"] = 1.into();
    for (wrong, member) in [
        (mark(length + 1), "/files"),
        (unknown, ""),
        (another_head, "/source_head_sequence"),
    ] {
        put(&wrong);
        let refusal = asked(out.path(), Some(&list)).expect_err("the mark is not this copy's");
        assert_eq!(refused(&refusal), invalid(member), "{refusal}");
    }

    put(&mark(length));
    let unlisted = asked(out.path(), None).expect_err("the frames of a copy have to be listed");
    assert_eq!(refused(&unlisted), arguments("/files_list"));
    assert!(empty(out.path()), "no refusal wrote anything");
    let before_plan = files(copy.path());
    let receipt = asked(out.path(), Some(&list)).expect("a marked copy is planned");
    assert_eq!(receipt.copied_at_unix_ms, Some(now));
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
    let members = |out: &Path| serde_json::json!({ "out_dir": out, "profile": "developer" });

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
    let whole = serde_json::json!({ "out_dir": out.path(), "profile": "developer" });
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
    for (members, member) in [
        (with("delete", true.into()), ""),
        (with("profile", "fixture".into()), ""),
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
    let cutoffs = |observations: u64, steps: u64, evidence: u64| {
        serde_json::json!({
            "out_dir": out.path(),
            "observations_before_unix_ms": observations,
            "steps_before_unix_ms": steps,
            "evidence_before_unix_ms": evidence,
        })
    };
    for (members, member) in [
        (cutoffs(now, now - 1, now), "/evidence_before_unix_ms"),
        (cutoffs(now - 1, now, now), "/steps_before_unix_ms"),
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
    let members = || serde_json::json!({ "out_dir": out.path(), "profile": "developer" });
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
