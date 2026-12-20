// SPDX-License-Identifier: AGPL-3.0-only

// DEPLOY-READ (0.12.182; the coordinator's ruling of 12-20; contracts/install-cli.md, "Update and
// rollback": the result's `verified`, and Status): two whole-tree reads that decided nothing are
// gone. On the fake host of `fixture.rs` and temporary roots with neutral builds:
// - t1: a live file damaged right after `verify_tree` (the host's step hook): the update ends done
//   and its `verified` is the count the step journalled (`files_verified`), every listed file,
//   though the tree no longer verifies: the end did not verify it again;
// - t2: an update stopped right after `verify_tree`, a live file damaged meanwhile, then resumed:
//   its `verified` is the count the step journalled, and the resume hashes no file;
// - t3: the same with the step's evidence as a build before 0.12.182 left it (no count):
//   `verified` counts the entries of the two live manifests, and the resume hashes no file;
// - t4: and with the live Runtime manifest unreadable too: `verified` is 0 and the update's answer
//   notes `live_build_invalid` naming that manifest, its read's failure as the cause;
// - t5: `install status` (the rescue module's `op status`) with a live file damaged: the rollback
//   window's row is given as the manifests say, and the call hashes no file.
// Slice 2 (contracts/install-cli.md, "Steps"): in an `update apply` that opened the operation just
// now, a file step not yet started is not looked at first, and a listed file swapped in is hashed
// by `verify_tree` alone; `resume` and an operation without `verify_tree` are as before:
// - t6: a fresh update: its plan under the writer lock hashes the live tree and the kept build
//   whole (and the four manifests of its file plan); then each part once after its copy, nothing
//   at the swap of a listed file, a manifest once after its swap's renames, and `verify_tree`
//   every listed file in place: each file swapped in is hashed twice after the plan;
// - t7: an update stopped between the two renames of a swap, resumed: that swap and every one
//   after it look at their file first and check it after, `verify_tree` hashes the listed files;
// - t8: an update stopped after its first `stage_file`, journalled done or (as after a stop
//   between the copy and the journal) started with its part complete, resumed with the part's
//   source moved away: the part is not copied again (a started one is looked at once) and the
//   update ends with the target's tree;
// - t9: a file damaged right after its swap (the host's step hook): `verify_tree` finds it and
//   the update is interrupted (`live_build_modified`); resumed as it is, found again; put right,
//   the resume ends the update and the tree verifies;
// - t10: `config replace` (no `verify_tree`) with no Runtime: its stage looks at its part and the
//   file first, then checks its part; its swap looks at the file first and checks it right after.
// Slice 3 (0.12.183; contracts/install-cli.md, "The composites"): the rescue module's `deploy <c>
// --dir <dir>` of a target kept already (its folder and both manifests there) reads nothing of
// `--dir`; the plan verifies the kept build:
// - t11: on a root that keeps `C2`, `deploy C2 --dir <the folder it was staged from>` (its
//   release-facts file beside, as the download leaves it) answers its stage as `deploy C2` does,
//   the kept build, with `dir_read` false, hands no `release stage` on and opens no stage; up to
//   the plan's first check-config only the plan's own files are hashed (both trees' listed files
//   once, four manifests), and every step after hashes what it hashes in `deploy C2` on a twin
//   root, item by item;
// - t12: an archive of that folder broken: the deploy installs the kept build all the same, says
//   it did not read `--dir`, and hashes no file of the folder;
// - t13: the kept build damaged: the plan refuses it (`build_invalid`), the stage step saying it
//   did not read `--dir`; nothing changed, no operation opened;
// - t14: a target not kept: `release stage` stages it from `--dir` as before (each archive and
//   `SHA256SUMS` hashed once), and the deploy hashes as many files as `release stage` and then
//   `deploy C2` hash on a twin root;
// - t15: `C2` in `state.json` but its folder taken away: `release stage` stages it from `--dir`
//   again as before and the deploy installs it, its stage step without `dir_read`; a manifest
//   taken away instead: `release stage` refuses the folder (`build_invalid`) as before.
// The files hashed are noted by `files::hashed`, in test builds only; the host's hooks (the first
// check-config of a plan, the end of each step) sort them by what hashed them. No device, no sleep.

use super::files::hashed;
use super::fixture::{BuildSpec, C1, C2, FakeHost, code, live_root, run, tree, word, write_json};
use crate::rescue::installed;
use actingcommand_contract::outcome::{CauseRelation, Outcome};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

/// A root whose live build is `C1` (adopted) and that keeps `C2` (staged from its release folder
/// as a local build).
fn prepared(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let release = base.join(format!("{name}-release"));
    BuildSpec::new(C2).write_release(&release);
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
    root
}

/// `update plan` to `C2`, no Runtime running: its plan id.
fn plan_id(host: &FakeHost, root: &Path) -> String {
    let planned = run(
        host,
        &["update", "plan", "--root", word(root), "--build", C2],
    );
    planned
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a plan id: {planned:?}"))
        .to_owned()
}

/// `update apply` to `C2` by the plan `plan`, no Runtime running.
fn apply(host: &FakeHost, root: &Path, plan: &str) -> super::Answer {
    run(
        host,
        &[
            "update",
            "apply",
            "--root",
            word(root),
            "--build",
            C2,
            "--plan",
            plan,
        ],
    )
}

/// `update plan` then `update apply` to `C2`, no Runtime running.
fn update(host: &FakeHost, root: &Path) -> super::Answer {
    let plan = plan_id(host, root);
    apply(host, root, &plan)
}

/// `install resume` of the operation `id`.
fn resume(host: &FakeHost, root: &Path, id: &str) -> super::Answer {
    run(host, &["resume", "--root", word(root), "--operation", id])
}

fn journal_path(root: &Path, operation_id: &str) -> PathBuf {
    root.join("install")
        .join("operations")
        .join(format!("{operation_id}.json"))
}

fn journal_of(root: &Path, operation_id: &str) -> Value {
    serde_json::from_slice(&fs::read(journal_path(root, operation_id)).expect("the journal"))
        .expect("journal JSON")
}

fn operation_id(answer: &super::Answer) -> String {
    answer
        .outcome
        .value("install_operation_id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("an operation id: {answer:?}"))
        .to_owned()
}

/// The step `verify_tree` of `journal`.
fn verify_tree(journal: &Value) -> Value {
    journal["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "verify_tree"))
        .cloned()
        .unwrap_or_else(|| panic!("no verify_tree: {journal}"))
}

/// The number of the step `verify_tree` of an update from `C1` to `C2` on a root [`prepared`]
/// makes: that of the same update on a twin root.
fn verify_tree_number(base: &Path) -> usize {
    let host = FakeHost::new(&base.join("work-twin"));
    let root = prepared(base, "twin", &host);
    let applied = update(&host, &root);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    verify_tree(&journal_of(&root, &operation_id(&applied)))["n"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .expect("the step's number")
}

/// How many files the two manifests of `C2` list.
fn listed() -> usize {
    let target = BuildSpec::new(C2);
    target.runtime.files.len() + target.tools.files.len()
}

/// The live file a test damages: listed by both builds' Runtime manifests, replaced by the update.
fn damaged(root: &Path) -> PathBuf {
    root.join("runtime").join("actingctl.exe")
}

/// Writes other bytes over the live file [`damaged`] names.
fn damage(root: &Path) {
    fs::write(damaged(root), b"damaged after verify_tree").expect("damage a live file");
}

/// An update to `C2` on `root` stopped right after its step `n` (`verify_tree`, done): its id.
fn stopped_after(host: &FakeHost, root: &Path, n: usize) -> String {
    host.crash_after.set(Some(n));
    let stopped = update(host, root);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    assert_eq!(verify_tree(&journal_of(root, &id))["state"], "done");
    id
}

/// The update's own answer within the answer of `install resume`: its `related` link, done.
fn ended(resumed: &super::Answer) -> &Outcome {
    assert_eq!(code(resumed), "install_command_done", "{resumed:?}");
    let ended = resumed
        .outcome
        .causes()
        .first()
        .map(|link| link.outcome())
        .unwrap_or_else(|| panic!("the update's own answer: {resumed:?}"));
    assert_eq!(ended.code().as_str(), "install_command_done", "{resumed:?}");
    assert_eq!(
        ended.value("operation").and_then(Value::as_str),
        Some("install_update_apply"),
        "{resumed:?}"
    );
    ended
}

/// The `note` links of `outcome` that are `live_build_invalid`.
fn unread_notes(outcome: &Outcome) -> Vec<&Outcome> {
    outcome
        .causes()
        .iter()
        .filter(|link| *link.relation() == CauseRelation::Note)
        .map(|link| link.outcome())
        .filter(|note| {
            note.value("install_refusal").and_then(Value::as_str) == Some("live_build_invalid")
        })
        .collect()
}

// t1: a live file damaged right after `verify_tree`: `verified` is the count the step journalled.
#[test]
fn deploy_read_t1_a_file_damaged_after_verify_tree_leaves_the_count_it_journalled() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "damaged", &host);
    let file = damaged(&root);
    *host.on_step.borrow_mut() = Some(Box::new(move |step| {
        if step == n {
            fs::write(&file, b"damaged after verify_tree").expect("damage a live file");
        }
    }));

    let applied = update(&host, &root);
    host.on_step.borrow_mut().take();
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert_eq!(applied.members["verified"], json!(listed()), "{applied:?}");
    assert!(unread_notes(&applied.outcome).is_empty(), "{applied:?}");
    let journal = journal_of(&root, &operation_id(&applied));
    assert_eq!(
        verify_tree(&journal)["evidence"],
        json!({"files_verified": listed()}),
        "{journal}"
    );
    // The damage stands and the tree does not verify: nothing after the step hashed it again.
    assert_eq!(
        fs::read(damaged(&root)).expect("the damaged file"),
        b"damaged after verify_tree"
    );
    assert!(super::manifest::verify_build(&root).is_err());
}

// t2: an update stopped after `verify_tree` and resumed answers the count the step journalled.
#[test]
fn deploy_read_t2_a_resumed_update_answers_the_count_its_verify_tree_journalled() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "resumed", &host);
    let id = stopped_after(&host, &root, n);
    let recorded = verify_tree(&journal_of(&root, &id))["evidence"]["files_verified"].clone();
    assert_eq!(recorded, json!(listed()));
    damage(&root);

    hashed::take();
    let resumed = resume(&host, &root, &id);
    assert_eq!(hashed::take(), 0, "the resume hashed files: {resumed:?}");
    let ended = ended(&resumed);
    assert_eq!(resumed.members["verified"], recorded, "{resumed:?}");
    assert!(unread_notes(ended).is_empty(), "{resumed:?}");
}

// t3: a journal whose `verify_tree` journalled no count (a build before 0.12.182): `verified`
// counts the live manifests' entries, and no file is hashed.
#[test]
fn deploy_read_t3_a_journal_without_the_count_counts_the_live_manifests_hashing_no_file() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "earlier", &host);
    let id = stopped_after(&host, &root, n);
    let mut journal = journal_of(&root, &id);
    journal["steps"][n - 1]["evidence"] = Value::Null;
    write_json(&journal_path(&root, &id), &journal);

    hashed::take();
    let resumed = resume(&host, &root, &id);
    assert_eq!(hashed::take(), 0, "the resume hashed files: {resumed:?}");
    let ended = ended(&resumed);
    assert_eq!(resumed.members["verified"], json!(listed()), "{resumed:?}");
    assert!(unread_notes(ended).is_empty(), "{resumed:?}");
}

// t4: no count journalled and the live Runtime manifest unreadable: `verified` is 0, and noted.
#[test]
fn deploy_read_t4_live_manifests_that_cannot_be_read_answer_zero_and_note_why() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "unread", &host);
    let id = stopped_after(&host, &root, n);
    let mut journal = journal_of(&root, &id);
    journal["steps"][n - 1]["evidence"] = Value::Null;
    write_json(&journal_path(&root, &id), &journal);
    let manifest = root.join("runtime").join("BUILD-MANIFEST.json");
    fs::write(&manifest, b"not a manifest").expect("spoil the live Runtime manifest");

    let resumed = resume(&host, &root, &id);
    let ended = ended(&resumed);
    assert_eq!(resumed.members["verified"], json!(0), "{resumed:?}");
    let notes = unread_notes(ended);
    assert_eq!(notes.len(), 1, "{resumed:?}");
    let note = notes[0];
    assert_eq!(note.code().as_str(), "install_command_refused", "{note:?}");
    assert_eq!(
        note.value("operation").and_then(Value::as_str),
        Some("install_update_apply"),
        "{note:?}"
    );
    let named = Path::new("runtime").join("BUILD-MANIFEST.json");
    assert!(
        note.value("path")
            .and_then(Value::as_str)
            .is_some_and(|path| Path::new(path).ends_with(&named)),
        "{note:?}"
    );
    assert_eq!(
        note.causes()
            .first()
            .map(|link| link.outcome().code().as_str()),
        Some("foreign_data_error"),
        "{note:?}"
    );
}

// t5: `install status` with a live file damaged: the rollback window as the manifests say, and no
// file hashed.
#[test]
fn deploy_read_t5_status_gives_the_rollback_window_from_the_manifests_alone() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "status", &host);
    let window = json!([{"commit": C2, "ledger_edge_passes": true}]);
    let before = run(&host, &["status", "--root", word(&root)]);
    assert_eq!(code(&before), "install_command_done", "{before:?}");
    assert_eq!(before.members["rollback_window"], window, "{before:?}");
    damage(&root);

    hashed::take();
    let status = run(&host, &["status", "--root", word(&root)]);
    assert_eq!(hashed::take(), 0, "the status hashed files: {status:?}");
    assert_eq!(code(&status), "install_command_done", "{status:?}");
    assert_eq!(status.members["rollback_window"], window, "{status:?}");
    // The live tree is damaged indeed: a verification would refuse it.
    assert!(super::manifest::verify_build(&root).is_err());
}

/// What the hooks [`watch`] sets saw hashed, each file relative to the root ([`relative`]): by
/// the plan of the next command until its first check-config (`plan`), then by each step until
/// it ended, with the step's number (`steps`).
#[derive(Default)]
struct Seen {
    plan: Vec<String>,
    steps: Vec<(usize, Vec<String>)>,
}

/// Sets the hooks of `host` to sort the files hashed from now on into a [`Seen`] of `root`; taken
/// off by [`unwatch`].
fn watch(host: &FakeHost, root: &Path) -> Rc<RefCell<Seen>> {
    hashed::take();
    let seen = Rc::new(RefCell::new(Seen::default()));
    let name = root.file_name().expect("the root's name").to_owned();
    let (planned, stepped) = (Rc::clone(&seen), Rc::clone(&seen));
    let plan_name = name.clone();
    *host.programs.on_check_config.borrow_mut() = Some(Box::new(move || {
        planned.borrow_mut().plan = relative(&plan_name, hashed::take_paths());
    }));
    *host.on_step.borrow_mut() = Some(Box::new(move |n: usize| {
        let files = relative(&name, hashed::take_paths());
        stepped.borrow_mut().steps.push((n, files));
    }));
    seen
}

/// Takes off the hooks [`watch`] set; the files hashed since the last step ended, relative to
/// `root`.
fn unwatch(host: &FakeHost, root: &Path) -> Vec<String> {
    host.on_step.replace(None);
    host.programs.on_check_config.replace(None);
    relative(
        root.file_name().expect("the root's name"),
        hashed::take_paths(),
    )
}

/// Each of `files` relative to the root whose folder is named `name`, with `/` separators; a file
/// outside it as it is.
fn relative(name: &OsStr, files: Vec<PathBuf>) -> Vec<String> {
    files
        .into_iter()
        .map(|file| {
            let parts = file
                .components()
                .map(|part| part.as_os_str())
                .collect::<Vec<_>>();
            match parts.iter().rposition(|part| *part == name) {
                Some(at) => parts[at + 1..]
                    .iter()
                    .map(|part| part.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
                None => file.display().to_string(),
            }
        })
        .collect()
}

fn sorted(mut files: Vec<String>) -> Vec<String> {
    files.sort();
    files
}

/// The files the two manifests of `C2` list, each as `<prefix><half>/<path>`, sorted.
fn listed_under(prefix: &str) -> Vec<String> {
    let target = BuildSpec::new(C2);
    let mut files = Vec::new();
    for (half, spec) in [("runtime", &target.runtime), ("tools", &target.tools)] {
        for (path, _) in &spec.files {
            files.push(format!("{prefix}{half}/{path}"));
        }
    }
    sorted(files)
}

/// The steps of an update from `C1` to `C2` on a root [`prepared`] makes: those of the same update
/// on a twin root.
fn twin_steps(base: &Path) -> Vec<Value> {
    let host = FakeHost::new(&base.join("work-twin"));
    let root = prepared(base, "twin", &host);
    let applied = update(&host, &root);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    journal_of(&root, &operation_id(&applied))["steps"]
        .as_array()
        .cloned()
        .expect("the steps")
}

/// A journalled step's number.
fn number(step: &Value) -> usize {
    step["n"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .expect("the step's number")
}

/// The path below `root` a journal names with `/` separators.
fn at(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// Whether the live tree of `root` verifies as the build `C2`.
fn verifies_as_target(root: &Path) -> bool {
    super::manifest::verify_build(root).is_ok_and(|build| build.commit == C2)
}

/// Asserts `answer` is an update interrupted by `verify_tree` finding the one file [`damaged`]
/// names modified.
fn assert_found(answer: &super::Answer) {
    assert_eq!(code(answer), "install_operation_interrupted", "{answer:?}");
    let cause = answer
        .outcome
        .causes()
        .first()
        .map(|link| link.outcome())
        .unwrap_or_else(|| panic!("the cause: {answer:?}"));
    assert_eq!(
        cause.value("install_refusal").and_then(Value::as_str),
        Some("live_build_modified"),
        "{answer:?}"
    );
    assert_eq!(
        cause.value("operation").and_then(Value::as_str),
        Some("install_update_apply"),
        "{answer:?}"
    );
    assert_eq!(cause.value("count"), Some(&json!(1)), "{answer:?}");
}

// t6: a fresh update: the plan under the writer lock hashes both trees whole; then each part once,
// a listed file not at its swap but once in place by `verify_tree`, a manifest once after its swap.
#[test]
fn deploy_read_t6_a_fresh_update_hashes_each_file_it_swaps_in_twice_after_its_plan() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "fresh", &host);
    let plan = plan_id(&host, &root);
    let seen = watch(&host, &root);
    let applied = apply(&host, &root, &plan);
    let after = unwatch(&host, &root);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert!(after.is_empty(), "hashed after the last step: {after:?}");
    assert!(verifies_as_target(&root));
    let seen = seen.borrow();

    // The plan under the writer lock: every listed file of the live tree and of the kept build
    // once (the two whole-tree verifications), and the two manifests of each (its file plan).
    let kept = format!("install/builds/{C2}/");
    let mut planned = listed_under("");
    planned.extend(listed_under(&kept));
    for half in ["runtime", "tools"] {
        planned.push(format!("{half}/BUILD-MANIFEST.json"));
        planned.push(format!("{kept}{half}/BUILD-MANIFEST.json"));
    }
    assert_eq!(sorted(seen.plan.clone()), sorted(planned));

    // Each step, in order, hashed what it checks and nothing it would have looked at first.
    let journal = journal_of(&root, &operation_id(&applied));
    let steps = journal["steps"].as_array().expect("the steps");
    let numbers = seen.steps.iter().map(|(n, _)| *n).collect::<Vec<_>>();
    assert_eq!(numbers, (1..=steps.len()).collect::<Vec<_>>(), "{journal}");
    let mut swapped = Vec::new();
    for (n, files) in &seen.steps {
        let step = &steps[n - 1];
        let named = |member: &str| step["intent"][member].as_str().expect("a path").to_owned();
        let expected = match step["kind"].as_str() {
            Some("stage_file") => vec![named("part")],
            Some("swap_file") => {
                swapped.push((named("dst"), named("part")));
                if named("dst").ends_with("/BUILD-MANIFEST.json") {
                    vec![named("dst")]
                } else {
                    Vec::new()
                }
            }
            Some("verify_tree") => listed_under(""),
            _ => Vec::new(),
        };
        assert_eq!(sorted(files.clone()), expected, "step {n}: {step}");
    }

    // Listed files and both manifests were swapped in, each hashed twice after the plan: its part
    // once, and itself once in place.
    let manifests = swapped
        .iter()
        .filter(|(dst, _)| dst.ends_with("/BUILD-MANIFEST.json"))
        .count();
    assert_eq!(manifests, 2, "{swapped:?}");
    assert!(swapped.len() > manifests, "{swapped:?}");
    let count = |file: &str| {
        seen.steps
            .iter()
            .flat_map(|(_, files)| files)
            .filter(|noted| noted.as_str() == file)
            .count()
    };
    for (dst, part) in &swapped {
        assert_eq!((count(part.as_str()), count(dst.as_str())), (1, 1), "{dst}");
    }
}

// t7: an update stopped between the two renames of a swap, resumed: that swap and every one after
// it look at their file first and check it after, as before.
#[test]
fn deploy_read_t7_a_resumed_swap_looks_first_and_checks_after_as_before() {
    let temp = TempDir::new().expect("tempdir");
    let first_swap = twin_steps(temp.path())
        .iter()
        .find(|step| step["kind"] == "swap_file" && step["intent"]["old"].is_string())
        .map(number)
        .expect("a swap that replaces a file");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "between", &host);
    host.crash_between_renames.set(Some(first_swap));
    let stopped = update(&host, &root);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    let journal = journal_of(&root, &id);
    let swap = &journal["steps"][first_swap - 1];
    assert_eq!(swap["state"], "started", "{journal}");
    let dst = swap["intent"]["dst"].as_str().expect("the file");
    assert!(!at(&root, dst).exists(), "{journal}");

    let seen = watch(&host, &root);
    let resumed = resume(&host, &root, &id);
    let after = unwatch(&host, &root);
    ended(&resumed);
    assert!(after.is_empty(), "hashed after the last step: {after:?}");
    assert!(verifies_as_target(&root));
    let seen = seen.borrow();
    let journal = journal_of(&root, &id);
    let steps = journal["steps"].as_array().expect("the steps");
    let numbers = seen.steps.iter().map(|(n, _)| *n).collect::<Vec<_>>();
    assert_eq!(
        numbers,
        (first_swap..=steps.len()).collect::<Vec<_>>(),
        "{journal}"
    );
    for (n, files) in &seen.steps {
        let step = &steps[n - 1];
        let expected = match step["kind"].as_str() {
            Some("swap_file") => {
                let dst = step["intent"]["dst"].as_str().expect("the file").to_owned();
                vec![dst.clone(), dst]
            }
            Some("verify_tree") => listed_under(""),
            _ => Vec::new(),
        };
        assert_eq!(sorted(files.clone()), expected, "step {n}: {step}");
    }
}

// t8: an update stopped after its first `stage_file`, the step journalled done or started with its
// part complete, resumed with the part's source moved away: the part is not copied again.
#[test]
fn deploy_read_t8_a_resume_does_not_copy_a_part_staged_already() {
    let temp = TempDir::new().expect("tempdir");
    let first_stage = twin_steps(temp.path())
        .iter()
        .find(|step| step["kind"] == "stage_file")
        .map(number)
        .expect("a stage step");
    for state in ["done", "started"] {
        let host = FakeHost::new(&temp.path().join(format!("work-{state}")));
        let root = prepared(temp.path(), &format!("staged-{state}"), &host);
        host.crash_after.set(Some(first_stage));
        let stopped = update(&host, &root);
        assert_eq!(
            code(&stopped),
            "install_operation_interrupted",
            "{state}: {stopped:?}"
        );
        let id = operation_id(&stopped);
        let mut journal = journal_of(&root, &id);
        let stage = journal["steps"][first_stage - 1].clone();
        assert_eq!(stage["state"], "done", "{journal}");
        // As a stop between the copy and the journal leaves it: started, its part complete.
        journal["steps"][first_stage - 1]["state"] = json!(state);
        write_json(&journal_path(&root, &id), &journal);
        let named = |member: &str| stage["intent"][member].as_str().expect("a path").to_owned();
        // A copy would fail: its source is not there.
        fs::rename(
            at(&root, &named("source")),
            temp.path().join(format!("source-{state}")),
        )
        .expect("move the source away");

        let seen = watch(&host, &root);
        let resumed = resume(&host, &root, &id);
        unwatch(&host, &root);
        ended(&resumed);
        assert!(verifies_as_target(&root), "{state}");
        let seen = seen.borrow();
        // Done: not run at all. Started: its part looked at once and found complete.
        let looked = seen
            .steps
            .iter()
            .find(|(n, _)| *n == first_stage)
            .map(|(_, files)| files.clone());
        let expected = (state == "started").then(|| vec![named("part")]);
        assert_eq!(looked, expected, "{state}");
        let part = named("part");
        let part_hashed = seen
            .steps
            .iter()
            .flat_map(|(_, files)| files)
            .filter(|file| **file == part)
            .count();
        assert_eq!(part_hashed, usize::from(state == "started"), "{state}");
    }
}

// t9: a file damaged right after its swap: `verify_tree` finds it and interrupts the update, a
// resume as it is finds it again, and once it is put right the resume ends the update.
#[test]
fn deploy_read_t9_a_file_damaged_after_its_swap_is_found_by_verify_tree() {
    let temp = TempDir::new().expect("tempdir");
    let swap = twin_steps(temp.path())
        .iter()
        .find(|step| {
            step["kind"] == "swap_file" && step["intent"]["dst"] == "runtime/actingctl.exe"
        })
        .map(number)
        .expect("the swap of the file damaged");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "swapped", &host);
    let file = damaged(&root);
    *host.on_step.borrow_mut() = Some(Box::new(move |step: usize| {
        if step == swap {
            fs::write(&file, b"damaged after its swap").expect("damage the swapped file");
        }
    }));
    let stopped = update(&host, &root);
    host.on_step.replace(None);
    assert_found(&stopped);
    let id = operation_id(&stopped);
    let journal = journal_of(&root, &id);
    assert_eq!(journal["steps"][swap - 1]["state"], "done", "{journal}");
    assert_eq!(verify_tree(&journal)["state"], "started", "{journal}");

    let again = resume(&host, &root, &id);
    assert_found(&again);

    fs::copy(
        at(&root, &format!("install/builds/{C2}/runtime/actingctl.exe")),
        damaged(&root),
    )
    .expect("put the file right");
    let resumed = resume(&host, &root, &id);
    ended(&resumed);
    assert_eq!(resumed.members["verified"], json!(listed()), "{resumed:?}");
    assert!(verifies_as_target(&root));
}

/// The journal of the one `config_replace` operation of `root`.
fn config_journal(root: &Path) -> Value {
    let journals = fs::read_dir(root.join("install").join("operations"))
        .expect("the journals")
        .map(|entry| entry.expect("a journal").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| {
            serde_json::from_slice::<Value>(&fs::read(path).expect("a journal"))
                .expect("journal JSON")
        })
        .filter(|journal| journal["kind"] == "config_replace")
        .collect::<Vec<_>>();
    assert_eq!(journals.len(), 1, "{journals:?}");
    journals.into_iter().next().expect("the journal")
}

// t10: `config replace` with no Runtime (an operation without `verify_tree`): its swap looks at the
// file first and checks it right after its renames, as before.
#[test]
fn deploy_read_t10_a_configuration_swap_is_checked_right_after_as_before() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "replaced", &host);
    let config = root.join("actingd.config.json");
    // The same document in other bytes, so that the file changes.
    let document: Value =
        serde_json::from_slice(&fs::read(&config).expect("the configuration")).expect("JSON");
    let candidate = temp.path().join("candidate.json");
    fs::write(&candidate, serde_json::to_vec(&document).expect("JSON")).expect("the candidate");

    let seen = watch(&host, &root);
    let (line, exit) = super::gate_479_inst_h::rescue_line(
        &host,
        &root,
        "config replace",
        json!({"file": word(&candidate)}),
    );
    unwatch(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    assert_eq!(
        fs::read(&config).expect("the configuration"),
        fs::read(&candidate).expect("the candidate")
    );
    let journal = config_journal(&root);
    let steps = journal["steps"].as_array().expect("the steps");
    let kinds = steps
        .iter()
        .map(|step| step["kind"].as_str().unwrap_or_default())
        .collect::<Vec<_>>();
    assert_eq!(kinds, ["stage_file", "swap_file"], "{journal}");
    let seen = seen.borrow();
    let numbers = seen.steps.iter().map(|(n, _)| *n).collect::<Vec<_>>();
    assert_eq!(numbers, [1, 2], "{journal}");
    let part = steps[0]["intent"]["part"].as_str().expect("the part");
    let file = "actingd.config.json";
    // The stage looks at its part and the file, copies, then checks its part (what the command
    // hashed before the operation opened comes first).
    assert!(
        seen.steps[0]
            .1
            .ends_with(&[part.to_owned(), file.to_owned(), part.to_owned()]),
        "{:?}",
        seen.steps[0]
    );
    // The swap looks at the file first and checks it right after its renames.
    assert_eq!(seen.steps[1].1, [file, file], "{:?}", seen.steps[1]);
}

/// The release folder [`prepared`] stages `C2` from for the root `name`.
fn release_of(base: &Path, name: &str) -> PathBuf {
    base.join(format!("{name}-release"))
}

/// Writes beside the archives of `release`, a release folder of `C2`, the release-facts file the
/// download leaves there, of the folder as it is now.
fn with_facts(release: &Path) {
    write_json(
        &release.join("release-facts.json"),
        &BuildSpec::new(C2).facts(release),
    );
}

/// The rescue module's `deploy` of `C2` on `root`, from `dir` when given: its line, its exit code,
/// and the installer commands it handed on, each by its first two words.
fn deploy_c2(host: &FakeHost, root: &Path, dir: Option<&Path>) -> (Value, u8, Vec<String>) {
    let mut params = json!({"target": C2});
    if let Some(dir) = dir {
        params["dir"] = json!(word(dir));
    }
    installed::take();
    let (line, exit) = super::gate_479_inst_h::rescue_line(host, root, "deploy", params);
    let handed = installed::take()
        .iter()
        .map(|words| {
            words
                .iter()
                .take(2)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    (line, exit, handed)
}

/// The members of the step `name` of the composite's answer `line`.
fn step_result<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["step"] == name))
        .map(|step| &step["result"])
        .unwrap_or_else(|| panic!("no step {name}: {line}"))
}

/// The names of the steps of the composite's answer `line`, in order.
fn step_names(line: &Value) -> Vec<&str> {
    line["steps"]
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .filter_map(|step| step["step"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

/// How many journals of the kind `kind` the root keeps.
fn journals_of(root: &Path, kind: &str) -> usize {
    fs::read_dir(root.join("install").join("operations"))
        .expect("the journals")
        .map(|entry| entry.expect("a journal").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter(|path| {
            let journal: Value =
                serde_json::from_slice(&fs::read(path).expect("a journal")).expect("journal JSON");
            journal["kind"] == kind
        })
        .count()
}

/// What the plan of an update from `C1` to `C2` hashes up to its first check-config, sorted: every
/// listed file of the live tree and of the kept build once, and the two manifests of each.
fn plan_hashes() -> Vec<String> {
    let kept = format!("install/builds/{C2}/");
    let mut planned = listed_under("");
    planned.extend(listed_under(&kept));
    for half in ["runtime", "tools"] {
        planned.push(format!("{half}/BUILD-MANIFEST.json"));
        planned.push(format!("{kept}{half}/BUILD-MANIFEST.json"));
    }
    sorted(planned)
}

/// `files` with every run of digits written `#`: the files an operation names after the clock
/// (its parts), the same on two twin roots whatever their clocks read.
fn masked(files: &[String]) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            let mut written = String::new();
            for character in file.chars() {
                if !character.is_ascii_digit() {
                    written.push(character);
                } else if !written.ends_with('#') {
                    written.push('#');
                }
            }
            written
        })
        .collect()
}

// t11: `deploy C2 --dir <dir>` of a kept build stages it as `deploy C2` does, reading nothing of
// `--dir`; nothing is hashed before the plan, and from the plan on it hashes what `deploy C2` does.
#[test]
fn deploy_read_t11_a_deploy_with_dir_of_a_kept_build_hashes_as_one_without_dir() {
    let temp = TempDir::new().expect("tempdir");
    let mut runs = Vec::new();
    for with_dir in [false, true] {
        let name = if with_dir { "with-dir" } else { "without-dir" };
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = prepared(temp.path(), name, &host);
        let release = release_of(temp.path(), name);
        with_facts(&release);
        let seen = watch(&host, &root);
        let (line, exit, handed) = deploy_c2(&host, &root, with_dir.then_some(release.as_path()));
        let after = unwatch(&host, &root);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
        assert_eq!(line["outcome"]["values"]["commit_sha"], C2, "{line}");
        assert_eq!(step_names(&line), ["stage", "plan", "apply"], "{line}");
        assert!(verifies_as_target(&root), "{name}");

        // The stage: the kept build, and with `--dir` that it was not read; no `release stage`
        // handed on, no stage opened (the one `prepared` opened alone).
        let mut stage = json!({"kept": C2});
        if with_dir {
            stage["dir_read"] = json!(false);
        }
        assert_eq!(step_result(&line, "stage"), &stage, "{line}");
        assert_eq!(handed, ["update plan", "update apply"], "{name}");
        assert_eq!(journals_of(&root, "release_stage"), 1, "{name}");

        // Up to the plan's first check-config only the plan's own files: the stage hashed none.
        let seen = seen.borrow();
        assert_eq!(sorted(seen.plan.clone()), plan_hashes(), "{name}");
        let steps = seen
            .steps
            .iter()
            .map(|(n, files)| (*n, masked(files)))
            .collect::<Vec<_>>();
        runs.push((sorted(seen.plan.clone()), steps, masked(&after)));
    }
    // From the plan on, the deploy with `--dir` hashed what the one without it hashed, item by
    // item: the plan, each step of the apply (its plan under the writer lock in its first), after.
    assert_eq!(runs[1], runs[0]);
}

// t12: an archive in `--dir` broken, the build kept: the deploy installs the kept build all the
// same, says it did not read `--dir`, and hashes no file of it.
#[test]
fn deploy_read_t12_a_broken_archive_in_dir_is_not_read_and_the_kept_build_is_installed() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "broken", &host);
    let release = release_of(temp.path(), "broken");
    with_facts(&release);
    let archive = release.join(BuildSpec::new(C2).runtime_zip_name());
    fs::write(&archive, b"not an archive").expect("break the archive");

    hashed::take();
    let (line, exit, handed) = deploy_c2(&host, &root, Some(release.as_path()));
    let in_release = hashed::take_paths()
        .iter()
        .filter(|file| file.starts_with(&release))
        .count();
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    assert_eq!(
        line["outcome"]["values"]["operation"], "install_deploy",
        "{line}"
    );
    assert_eq!(line["outcome"]["values"]["commit_sha"], C2, "{line}");
    assert_eq!(
        step_result(&line, "stage"),
        &json!({"kept": C2, "dir_read": false}),
        "{line}"
    );
    assert_eq!(handed, ["update plan", "update apply"]);
    assert_eq!(in_release, 0, "no file of `--dir` hashed");
    assert_eq!(journals_of(&root, "release_stage"), 1);
    // What is installed is the kept build: the live tree verifies as `C2`; the archive as it was.
    assert!(verifies_as_target(&root));
    assert_eq!(fs::read(&archive).expect("the archive"), b"not an archive");
}

// t13: the kept build damaged: the plan refuses it, the stage step saying `--dir` was not read;
// nothing changed and no operation opened.
#[test]
fn deploy_read_t13_a_damaged_kept_build_is_refused_by_the_plan_and_nothing_changes() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "spoilt", &host);
    let release = release_of(temp.path(), "spoilt");
    with_facts(&release);
    fs::write(
        at(&root, &format!("install/builds/{C2}/runtime/actingctl.exe")),
        b"damaged after its stage",
    )
    .expect("damage the kept build");
    let before = tree(&root);

    let (line, exit, handed) = deploy_c2(&host, &root, Some(release.as_path()));
    assert_eq!(exit, 1, "{line}");
    let outcome = &line["outcome"];
    assert_eq!(outcome["code"], "install_command_refused", "{line}");
    assert_eq!(
        outcome["values"]["install_refusal"], "build_invalid",
        "{line}"
    );
    assert_eq!(
        outcome["values"]["operation"], "install_update_plan",
        "{line}"
    );
    assert_eq!(outcome["values"]["commit_sha"], C2, "{line}");
    assert_eq!(outcome["values"]["count"], 1, "{line}");
    assert_eq!(step_names(&line), ["stage"], "{line}");
    assert_eq!(
        step_result(&line, "stage"),
        &json!({"kept": C2, "dir_read": false}),
        "{line}"
    );
    assert_eq!(handed, ["update plan"]);
    // Nothing changed and no operation opened: the root byte for byte as it was.
    assert_eq!(tree(&root), before);
}

// t14: `deploy C2 --dir <dir>` of a build not kept: `release stage` stages it from `--dir` as
// before, and the deploy hashes as many files as `release stage` and then `deploy C2` on a twin.
#[test]
fn deploy_read_t14_a_deploy_with_dir_of_a_build_not_kept_stages_it_as_before() {
    let temp = TempDir::new().expect("tempdir");
    let mut totals = Vec::new();
    for staged_first in [true, false] {
        let name = if staged_first {
            "staged-first"
        } else {
            "staged-by-deploy"
        };
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = live_root(temp.path(), name, &BuildSpec::new(C1));
        let adopted = run(&host, &["adopt", "--root", word(&root)]);
        assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
        let release = release_of(temp.path(), name);
        let target = BuildSpec::new(C2);
        target.write_release(&release);
        let facts = release.join("release-facts.json");
        write_json(&facts, &target.facts(&release));

        hashed::take();
        if staged_first {
            let staged = run(
                &host,
                &[
                    "release",
                    "stage",
                    "--root",
                    word(&root),
                    "--dir",
                    word(&release),
                    "--facts",
                    word(&facts),
                    "--expect-commit",
                    C2,
                ],
            );
            assert_eq!(code(&staged), "install_command_done", "{staged:?}");
        }
        let dir = (!staged_first).then_some(release.as_path());
        let (line, exit, handed) = deploy_c2(&host, &root, dir);
        let files = hashed::take_paths();
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
        assert!(verifies_as_target(&root), "{name}");
        // `release stage` read the folder: each archive and `SHA256SUMS` hashed once.
        let in_release = files
            .iter()
            .filter(|file| file.starts_with(&release))
            .count();
        assert_eq!(in_release, 3, "{name}: {files:?}");
        assert_eq!(journals_of(&root, "release_stage"), 1, "{name}");
        if staged_first {
            assert_eq!(handed, ["update plan", "update apply"], "{name}");
        } else {
            // The stage step is `release stage`'s answer, the build staged anew, as before.
            assert_eq!(
                handed,
                ["release stage", "update plan", "update apply"],
                "{name}"
            );
            let stage = step_result(&line, "stage");
            assert_eq!(stage["unchanged"], json!(false), "{line}");
            assert!(stage.get("dir_read").is_none(), "{line}");
        }
        totals.push(files.len());
    }
    assert_eq!(totals[1], totals[0], "`release stage` then `deploy C2`");
}

// t15 (the coordinator's ruling of 12-20): `state.json` keeps `C2` but its folder is gone, or one
// of its manifests: `deploy C2 --dir <dir>` hands the stage to `release stage` from `--dir` as
// before. The folder gone: staged anew and installed, the stage step `release stage`'s answer,
// without `dir_read`. A manifest gone: `release stage` refuses the folder there (`build_invalid`)
// as before, and nothing is installed.
#[test]
fn deploy_read_t15_a_kept_build_whose_folder_or_manifest_is_gone_is_staged_from_dir_as_before() {
    let temp = TempDir::new().expect("tempdir");
    for gone in ["folder", "manifest"] {
        let name = format!("{gone}-gone");
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = prepared(temp.path(), &name, &host);
        let release = release_of(temp.path(), &name);
        with_facts(&release);
        let kept = format!("install/builds/{C2}");
        let taken = if gone == "folder" {
            at(&root, &kept)
        } else {
            at(&root, &format!("{kept}/tools/BUILD-MANIFEST.json"))
        };
        fs::rename(taken, temp.path().join(format!("{name}-taken"))).expect("take it away");

        let (line, exit, handed) = deploy_c2(&host, &root, Some(release.as_path()));
        if gone == "folder" {
            assert_eq!(exit, 0, "{line}");
            assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
            assert_eq!(line["outcome"]["values"]["commit_sha"], C2, "{line}");
            assert_eq!(step_names(&line), ["stage", "plan", "apply"], "{line}");
            assert_eq!(
                handed,
                ["release stage", "update plan", "update apply"],
                "{name}"
            );
            let stage = step_result(&line, "stage");
            assert_eq!(stage["unchanged"], json!(false), "{line}");
            assert!(stage.get("dir_read").is_none(), "{line}");
            assert_eq!(journals_of(&root, "release_stage"), 2, "{name}");
            // The kept folder is back, and its build is what is installed.
            assert!(
                super::manifest::verify_build(&at(&root, &kept))
                    .is_ok_and(|build| build.commit == C2)
            );
            assert!(verifies_as_target(&root));
        } else {
            assert_eq!(exit, 1, "{line}");
            let outcome = &line["outcome"];
            assert_eq!(outcome["code"], "install_command_refused", "{line}");
            assert_eq!(
                outcome["values"]["install_refusal"], "build_invalid",
                "{line}"
            );
            assert_eq!(
                outcome["values"]["operation"], "install_release_stage",
                "{line}"
            );
            assert!(step_names(&line).is_empty(), "{line}");
            assert_eq!(handed, ["release stage"], "{name}");
            assert_eq!(journals_of(&root, "release_stage"), 1, "{name}");
            // The live build is still `C1`.
            assert!(super::manifest::verify_build(&root).is_ok_and(|build| build.commit == C1));
        }
    }
}
