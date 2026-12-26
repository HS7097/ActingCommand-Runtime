// SPDX-License-Identifier: AGPL-3.0-only

// LAB-DECOUPLE fix 1 (0.12.190; the coordinator's work order of 2026-12-26 on the review of
// LAB-DECOUPLE; contracts/install-cli.md, "An actingd that is not the Runtime"): a Lab command starts
// an `actingcommand-actingd.exe` of its own (`check-config`, `record draft`, `diagnose`), and since a
// running `actinglab.exe` no longer keeps a deploy waiting, that child meets the deploy itself. It
// never leaves the Runtime down. The Lab program `actinglab.exe` (5601) runs throughout and is the
// child's (5602) parent; the root's Runtime runs and holds one instance.
// - `a_lab_childs_actingd_refuses_the_deploy_before_anything_is_paused`: the child runs when the
//   deploy is planned: the plan tells it from the Runtime by the process that holds the owner lock
//   and names it with its parent; the deploy refuses `running_image_blocks` with nothing paused,
//   closed or changed, and goes through once the child ended;
// - `a_lab_childs_actingd_that_ends_in_time_only_delays_the_deploy`: the child starts after the plan
//   and ends within the close's wait: the deploy is done;
// - `a_lab_childs_actingd_that_never_ends_leaves_the_runtime_running`: it never ends. Started before
//   the close, it ends the deploy `running_image_blocks` with no file changed, the Runtime started
//   again and its pause handed back; started after the files were swapped, the new build starts
//   beside it; started beside a new build that fails its checks, the automatic rollback goes through
//   to the previous build.
// The machine is the fake host of `fixture.rs` with its fake Runtime, fake process list and fake
// clock: no device, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{BuildSpec, C1, C2, FakeHost, Visitor, code, live_root, run, tree, word};
use super::host::{Host, RunningImage};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The Lab program that runs throughout, and the actingd it starts.
const LAB: u32 = 5_601;
const CHILD: u32 = 5_602;
/// The instance the Runtime holds.
const NODE: &str = "node.a";

/// A neutral build of `commit` whose `tools\` also holds `actinglab.exe`.
fn with_lab(commit: &str) -> BuildSpec {
    let mut build = BuildSpec::new(commit);
    build.tools.files.push((
        "actinglab.exe".to_owned(),
        format!("neutral lab {commit}").into_bytes(),
    ));
    build
}

/// The running image of the file `relative` (`/` separators) of `root`, started by `parent`.
fn image(root: &Path, relative: &str, pid: u32, parent: Option<u32>) -> RunningImage {
    let plain = super::files::plain(&fs::canonicalize(root).expect("the canonical root"));
    RunningImage {
        pid,
        path: format!("{plain}\\{}", relative.replace('/', "\\")),
        mcp_serve: false,
        parent_pid: parent,
    }
}

/// The Lab's child of `root`.
fn child(root: &Path) -> RunningImage {
    image(root, "runtime/actingcommand-actingd.exe", CHILD, Some(LAB))
}

/// The child starts once the fake machine did what begins with `after`, and runs for `lasts_ms`
/// (`None`: it never ends).
fn child_starts(host: &FakeHost, root: &Path, after: &str, lasts_ms: Option<u64>) {
    host.visitor.replace(Some(Visitor {
        after: after.to_owned(),
        image: child(root),
        lasts_ms,
        found_at: None,
    }));
}

/// A root whose live build is C1 (adopted), with C2 kept and a start of C1 logged (its own open, for
/// the rollback gate); its Runtime runs and so does the Lab program.
fn prepared(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = live_root(base, name, &with_lab(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let release = base.join(format!("{name}-release"));
    with_lab(C2).write_release(&release);
    let staged = run(
        host,
        &[
            "release",
            "stage",
            "--root",
            word(&root),
            "--dir",
            word(&release),
            "--local-build",
        ],
    );
    assert_eq!(code(&staged), "install_command_done", "{staged:?}");
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 900, "import_ms": 0,
        "timeout_ms": 600_000}});
    let at = host.now_unix_ms();
    fs::write(
        root.join(format!("actingd-{at}.log")),
        format!("OUTCOME actingd: {open}\n"),
    )
    .expect("the live build's start log");
    host.runtime.boot(&[NODE]);
    host.processes
        .borrow_mut()
        .push(image(&root, "tools/actinglab.exe", LAB, None));
    host.log.borrow_mut().clear();
    root
}

/// `deploy` of C2 on `root` as the Lab's rescue module answers it, with `params`; its line and exit.
fn deploy(host: &FakeHost, root: &Path, params: Value) -> (Value, u8) {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
    let context = Context {
        host,
        location: &location,
        initiator: Initiator::LabRescue,
    };
    let mut members = Map::new();
    members.insert("target".to_owned(), json!(C2));
    if let Value::Object(more) = params {
        members.extend(more);
    }
    match rescue::answer_with(&context, "deploy", &members) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("deploy: a line, not {other:?}"),
    }
}

/// The result of the step `name` of a deploy's line.
fn step<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|found| found["step"].as_str() == Some(name))
        })
        .map(|found| &found["result"])
        .unwrap_or_else(|| panic!("no step {name}: {line}"))
}

/// The pids of a list of running images.
fn pids(images: &Value) -> Vec<u64> {
    images
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|listed| listed["pid"].as_u64())
        .collect()
}

/// What the Runtime was asked, in order, the hold's reason (the deploy's own, by its time) cut off.
fn asked(host: &FakeHost) -> Vec<String> {
    host.runtime
        .calls
        .borrow()
        .iter()
        .map(|call| match call.split_once(" lab-deploy-") {
            Some((paused, _)) => paused.to_owned(),
            None => call.clone(),
        })
        .collect()
}

/// Asserts `line` names the child with its parent in `named`, the first of a list.
fn assert_names_the_child(named: &Value, line: &Value) {
    assert_eq!(pids(named), [u64::from(CHILD)], "{line}");
    assert_eq!(named[0]["parent_pid"], json!(LAB), "{line}");
    assert!(
        named[0]["parent_path"]
            .as_str()
            .is_some_and(|path| path.ends_with("\\tools\\actinglab.exe")),
        "{line}"
    );
}

/// Asserts the deploy that answered `line` was refused `refusal`.
fn assert_refused(line: &Value, exit: u8, refusal: &str) {
    assert_eq!(exit, 1, "{line}");
    let outcome = &line["outcome"];
    assert_eq!(outcome["code"], "install_command_refused", "{line}");
    assert_eq!(outcome["values"]["install_refusal"], refusal, "{line}");
}

/// Asserts the root holds the build `commit` whole with no operation unfinished, and its Runtime runs
/// with nothing paused.
fn assert_runs(host: &FakeHost, root: &Path, commit: &str, line: &Value) {
    let build = with_lab(commit);
    for (half, spec) in [("runtime", &build.runtime), ("tools", &build.tools)] {
        let live = tree(&root.join(half));
        for (path, bytes) in spec.entries() {
            assert_eq!(live.get(&path), Some(&bytes), "{half}/{path}: {line}");
        }
    }
    assert!(
        !root.join("install").join("current.json").exists(),
        "{line}"
    );
    assert!(host.runtime.running.get(), "a Runtime runs: {line}");
    assert_eq!(host.runtime.pause_of(NODE), None, "{line}");
}

// The child runs when the deploy is planned. Before, it was counted as the Runtime and the deploy
// paused, closed the Runtime and ended there.
#[test]
fn a_lab_childs_actingd_refuses_the_deploy_before_anything_is_paused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "planned", &host);
    let owner = u64::from(host.runtime.owner.borrow().pid);
    host.processes.borrow_mut().push(child(&root));

    // The plan: the Runtime is the process that holds the owner lock; the child blocks, named with
    // its parent, which itself is only renamed aside.
    let (planned, exit) = deploy(&host, &root, json!({"plan": true}));
    assert_eq!(exit, 0, "{planned}");
    let running = &step(&planned, "plan")["running"];
    assert_eq!(pids(&running["runtime"]), [owner], "{planned}");
    assert_eq!(pids(&running["renamed_lab"]), [u64::from(LAB)], "{planned}");
    assert_names_the_child(&running["blocked"], &planned);

    let (refused, exit) = deploy(&host, &root, json!({}));
    assert_refused(&refused, exit, "running_image_blocks");
    assert_eq!(
        refused["outcome"]["values"]["pid"],
        json!(CHILD),
        "{refused}"
    );
    assert_names_the_child(&refused["running"]["blocked"], &refused);
    assert!(asked(&host).is_empty(), "{:?}", asked(&host));
    assert_runs(&host, &root, C1, &refused);

    // The child ended; the Lab program runs on.
    host.processes
        .borrow_mut()
        .retain(|running| running.pid != CHILD);
    let (deployed, exit) = deploy(&host, &root, json!({}));
    assert_eq!(exit, 0, "{deployed}");
    assert_runs(&host, &root, C2, &deployed);
}

// The child starts after the plan and is there when the Runtime is closed; it ends five seconds
// later, well within the close's wait (`install.stop.shutdown_wait_ms`, 60 s). Before, the close
// looked once and the deploy ended with no Runtime.
#[test]
fn a_lab_childs_actingd_that_ends_in_time_only_delays_the_deploy() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "delayed", &host);
    child_starts(&host, &root, &format!("pause {NODE}"), Some(5_000));

    let (deployed, exit) = deploy(&host, &root, json!({}));
    assert_eq!(exit, 0, "{deployed}");
    assert_eq!(
        deployed["outcome"]["code"], "install_command_done",
        "{deployed}"
    );
    assert!(
        host.visitor
            .borrow()
            .as_ref()
            .is_some_and(|visitor| visitor.found_at.is_some()),
        "the close met the child"
    );
    assert_eq!(
        asked(&host),
        [
            format!("pause {NODE}"),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            format!("resume {NODE}"),
        ]
    );
    assert!(
        step(&deployed, "stop")["close"][0]["evidence"]
            .get("beside")
            .is_none(),
        "{deployed}"
    );
    assert_runs(&host, &root, C2, &deployed);
}

// The child never ends. Before, each of these ended with no Runtime running.
#[test]
fn a_lab_childs_actingd_that_never_ends_leaves_the_runtime_running() {
    let temp = TempDir::new().expect("tempdir");

    // It started before the close: past the wait the deploy is refused as its plan would have been,
    // naming the child, no file changed; the build that ran is started again beside it and the
    // instance handed back.
    let host = FakeHost::new(&temp.path().join("work-close"));
    let root = prepared(temp.path(), "returned", &host);
    child_starts(&host, &root, &format!("pause {NODE}"), None);
    let (refused, exit) = deploy(&host, &root, json!({}));
    assert_refused(&refused, exit, "running_image_blocks");
    assert_eq!(
        refused["outcome"]["values"]["pid"],
        json!(CHILD),
        "{refused}"
    );
    assert_names_the_child(&refused["blocked_by"], &refused);
    assert_eq!(refused["rollback"]["to"], C1, "{refused}");
    assert_eq!(refused["rollback"]["released"], json!(true), "{refused}");
    assert_eq!(refused["hold"]["kept"], json!(false), "{refused}");
    assert_eq!(refused["replaced"], json!(0), "{refused}");
    assert_eq!(
        asked(&host),
        [
            format!("pause {NODE}"),
            "shutdown".to_owned(),
            format!("spawn {C1}"),
            format!("resume {NODE}"),
        ]
    );
    assert_runs(&host, &root, C1, &refused);

    // It started once the new files were in place and recorded (the step's number is that of the
    // deploy above, which planned the same steps): the new build starts beside it.
    let id = refused["outcome"]["values"]["install_operation_id"]
        .as_str()
        .unwrap_or_else(|| panic!("an operation id: {refused}"));
    let journal: Value = serde_json::from_slice(
        &fs::read(
            root.join("install")
                .join("operations")
                .join(format!("{id}.json")),
        )
        .expect("the journal"),
    )
    .expect("journal JSON");
    let recorded = journal["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "record_state"))
        .and_then(|step| step["n"].as_u64())
        .unwrap_or_else(|| panic!("the step record_state: {journal}"));
    let host = FakeHost::new(&temp.path().join("work-start"));
    let root = prepared(temp.path(), "beside", &host);
    child_starts(&host, &root, &format!("step {recorded}"), None);
    let (deployed, exit) = deploy(&host, &root, json!({}));
    assert_eq!(exit, 0, "{deployed}");
    assert_names_the_child(&step(&deployed, "start")["start"]["beside"], &deployed);
    assert_runs(&host, &root, C2, &deployed);

    // It started beside a new build that then fails a check: the rollback gate does not refuse it,
    // the new Runtime is closed, the files are put back beside it and the previous build runs.
    let host = FakeHost::new(&temp.path().join("work-rollback"));
    let root = prepared(temp.path(), "rolled-back", &host);
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    child_starts(&host, &root, &format!("spawn {C2}"), None);
    let (rolled_back, exit) = deploy(&host, &root, json!({}));
    assert_refused(&rolled_back, exit, "deploy_rolled_back");
    assert_eq!(
        asked(&host),
        [
            format!("pause {NODE}"),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            "shutdown".to_owned(),
            format!("spawn {C1}"),
            format!("resume {NODE}"),
        ]
    );
    assert_runs(&host, &root, C1, &rolled_back);
}
