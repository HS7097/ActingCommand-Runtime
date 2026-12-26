// SPDX-License-Identifier: AGPL-3.0-only

// #503 INST-KEEP (0.12.133; contracts/install-cli.md, "What an update keeps"; the coordinator's
// work order after a root kept every build and every renamed program file until its state disk was
// full; fix round 1, the coordinator's rulings of 2026-12-04): the step `prune` that ends an update
// that succeeded. On the fake host of `fixture.rs` and temporary roots whose listing of kept builds
// each test extends with neutral entries and folders:
// - t1: the ten kept builds listed last stay, whatever operation their entries name; beyond them
//   the live build, the build it replaced and, after a second update, the build an undo of that
//   update makes the rollback target stay; an older one is set aside and goes, folder and entry; a
//   folder an earlier update set aside, which `leftovers` lists, goes; entries whose folder is
//   gone are dropped, one note, no error;
// - t2: of the renamed program files those of the update and of the newest operation before it
//   stay (an update's own `.old-<ms>`, a `.rolledback-<ms>` by the operation it falls after, a
//   stamp before every journal an operation of its own); the others go, and `leftovers` lists
//   exactly what stayed;
// - t3: a file and a build a running process's image is or lies below stay, noted; the update
//   stands;
// - t4: a file whose removal fails (held open without sharing its deletion) stays, noted with the
//   OS failure; a build folder that holds a junction and one that is one stay, noted, nothing
//   behind them touched; the update stands;
// - t5: an update refused after it opened, one rolled back by itself and one interrupted remove
//   nothing and journal no `prune`; `resume` of the interrupted one prunes;
// - t6: names that are no renamed program file or kept build's folder, a program folder's
//   subfolders, the root, `install\` and the state root are not touched;
// - t7: while the running processes cannot be read nothing is removed, noted; the update stands;
// - t8: a composite update prunes last: after its start, its post-start check and, when planned,
//   the release of its hold;
// - t9: after a prune, the undo of the update makes the build before it live again;
// - t10: after a prune, the rollback to the build the update replaced applies; it journals no
//   `prune` and removes nothing an update would;
// - t11: while `install\builds\` is a junction no build goes and no entry is dropped, noted;
// - t12: a program folder that is a junction is not entered, noted; the other one is pruned;
// - t13: with the clock set back before the operations that left renamed files, the update's own
//   files stay, and the update, stopped after its `prune`, is undone to the build before it;
// - t14: an update stopped right after its `prune` answers that step's notes once resumed.
// No device, no sleep.

use super::fixture::{BuildSpec, C1, C2, FakeHost, code, live_root, run, tree, word, write_json};
use super::host::{Host, RunningImage};
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

const C3: &str = "3333333333333333333333333333333333333333";
/// The operations the neutral entries a test lists name: after every operation of the fake clock
/// (the listing's order ranks the entries, not these).
const LATER: u64 = 1_900_000_000_000;
/// The operations t1's neutral entries name: before every operation of the fake clock, though
/// they are listed after C1 and C2.
const EARLIER: u64 = 1_700_000_000_000;
/// The hold's reason of the composites.
const HOLD: &str = "deploy-keep";
/// `FILE_SHARE_READ`: a handle that lets others read the file, not delete it.
const SHARE_READ: u32 = 0x1;
/// The caveats of the step `prune`.
const PRUNE_CAVEATS: [&str; 5] = [
    "build_folder_missing",
    "prune_item_held",
    "prune_item_failed",
    "prune_build_linked",
    "prune_unprobed",
];

/// A neutral kept build's commit.
fn neutral(index: u64) -> String {
    format!("{:040x}", 0x00f0_0000 + index)
}

/// A root whose live build is `C1` (adopted), with `target` kept and a start of `C1` logged after
/// the adopt (the previous build's own open, for a rollback's gate).
fn prepared_with(base: &Path, name: &str, host: &FakeHost, target: &BuildSpec) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    stage(host, base, &root, target);
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 900, "import_ms": 0,
        "timeout_ms": 600_000}});
    let at = host.now_unix_ms();
    fs::write(
        root.join(format!("actingd-{at}.log")),
        format!("OUTCOME actingd: {open}\n"),
    )
    .expect("the previous build's start log");
    root
}

/// [`prepared_with`] with `C2` kept.
fn prepared(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    prepared_with(base, name, host, &BuildSpec::new(C2))
}

/// Stages `spec` on `root` from a release folder of its own, as a local build.
fn stage(host: &FakeHost, base: &Path, root: &Path, spec: &BuildSpec) {
    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let release = base.join(format!("{name}-release-{}", &spec.commit[..8]));
    spec.write_release(&release);
    let staged = run(
        host,
        &[
            "release",
            "stage",
            "--root",
            word(root),
            "--dir",
            word(&release),
            "--local-build",
        ],
    );
    assert_eq!(code(&staged), "install_command_done", "{staged:?}");
}

fn plan_id(answer: &super::Answer) -> String {
    answer
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a plan id: {answer:?}"))
        .to_owned()
}

/// `update plan` then `update apply` to `commit`, no Runtime running.
fn update(host: &FakeHost, root: &Path, commit: &str) -> super::Answer {
    let planned = run(
        host,
        &["update", "plan", "--root", word(root), "--build", commit],
    );
    let plan = plan_id(&planned);
    run(
        host,
        &[
            "update",
            "apply",
            "--root",
            word(root),
            "--build",
            commit,
            "--plan",
            plan.as_str(),
        ],
    )
}

/// The composite update to `C2`: planned with `--preview`, applied with `--stop --hold --start`.
fn composite(host: &FakeHost, root: &Path) -> super::Answer {
    let planned = run(
        host,
        &[
            "update",
            "plan",
            "--root",
            word(root),
            "--build",
            C2,
            "--preview",
        ],
    );
    let plan = plan_id(&planned);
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
            plan.as_str(),
            "--stop",
            "--hold",
            HOLD,
            "--start",
        ],
    )
}

/// `rollback plan` then `rollback apply` to `C1`.
fn rollback(host: &FakeHost, root: &Path) -> super::Answer {
    let planned = run(
        host,
        &["rollback", "plan", "--root", word(root), "--to", C1],
    );
    assert_eq!(code(&planned), "install_command_done", "{planned:?}");
    let plan = plan_id(&planned);
    run(
        host,
        &[
            "rollback",
            "apply",
            "--root",
            word(root),
            "--to",
            C1,
            "--plan",
            plan.as_str(),
        ],
    )
}

/// `undo` of the operation `id`.
fn undo(host: &FakeHost, root: &Path, id: &str) -> super::Answer {
    run(host, &["undo", "--root", word(root), "--operation", id])
}

/// The commit of the build the root's program folders hold, when they hold one whole.
fn root_build(root: &Path) -> Option<String> {
    super::manifest::verify_build(root)
        .ok()
        .map(|build| build.commit)
}

/// The number of the step `prune` of an update from `C1` to `C2` on a root [`prepared`] makes:
/// that of the same update on a twin root.
fn prune_number(base: &Path) -> usize {
    let host = FakeHost::new(&base.join("work-twin"));
    let root = prepared(base, "twin", &host);
    let applied = update(&host, &root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    prune_step(&journal_of(&root, &operation_id(&applied)))["n"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .expect("the step prune's number")
}

/// Lists `commit` in the root's `state.json`, its entry naming the operation of `ms`, with a
/// folder that holds one file when `folder`.
fn keep_build(root: &Path, commit: &str, ms: u64, folder: bool) {
    if folder {
        let base = build_folder(root, commit).join("runtime");
        fs::create_dir_all(&base).expect("a kept build's folder");
        fs::write(base.join("neutral.bin"), commit.as_bytes()).expect("a kept build's file");
    }
    let path = root.join("install").join("state.json");
    let mut state: Value =
        serde_json::from_slice(&fs::read(&path).expect("state.json")).expect("state JSON");
    state["builds"]
        .as_array_mut()
        .expect("the kept builds")
        .push(
            json!({"commit": commit, "tag": null, "origin": "local_build",
                     "operation_id": format!("op-{ms}")}),
        );
    write_json(&path, &state);
}

fn build_folder(root: &Path, commit: &str) -> PathBuf {
    root.join("install").join("builds").join(commit)
}

/// The root's `state.json`.
fn state_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("install").join("state.json")).expect("state.json"))
        .expect("state JSON")
}

/// The commits `state.json` lists, in its order.
fn listed(root: &Path) -> Vec<String> {
    state_of(root)["builds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|build| build["commit"].as_str())
        .map(str::to_owned)
        .collect()
}

/// The milliseconds of the root's journalled operations, oldest first.
fn operations(root: &Path) -> Vec<u64> {
    let paths = super::state::Paths::resolve(root).expect("the root");
    super::journal::operation_ids(&paths)
        .expect("the journals")
        .iter()
        .map(String::as_str)
        .filter_map(super::journal::operation_ms)
        .collect()
}

/// The path below `root` that `relative` names (`/` separators).
fn below(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// [`below`] the canonical root, in its ordinary spelling: as the installer and the process probe
/// name it.
fn plain_below(root: &Path, relative: &str) -> String {
    super::files::plain(&below(
        &fs::canonicalize(root).expect("the canonical root"),
        relative,
    ))
}

/// Writes a file at `relative` below `root` (its folder made), its bytes its name.
fn renamed(root: &Path, relative: &str) -> PathBuf {
    let path = below(root, relative);
    fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    fs::write(&path, relative.as_bytes()).expect("a renamed program file");
    path
}

/// `install/builds/<commit>.pruning-<ms>`: the folder the step sets aside, relative to the root.
fn set_aside(commit: &str, ms: u64) -> String {
    format!("install/builds/{commit}{}{ms}", super::keep::SET_ASIDE)
}

fn journal_of(root: &Path, operation_id: &str) -> Value {
    serde_json::from_slice(
        &fs::read(
            root.join("install")
                .join("operations")
                .join(format!("{operation_id}.json")),
        )
        .expect("the journal"),
    )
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

/// The step `prune` of `journal`; `null` when it has none.
fn prune_step(journal: &Value) -> Value {
    journal["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "prune"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// The kinds of the steps of `journal`, in order.
fn step_kinds(journal: &Value) -> Vec<String> {
    journal["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["kind"].as_str())
        .map(str::to_owned)
        .collect()
}

/// The strings of a JSON list, as a set.
fn set_of(list: &Value) -> BTreeSet<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Every `install_caveat_noted` note of the answer's outcome.
fn notes(answer: &super::Answer) -> Vec<&Outcome> {
    caveats_of(&answer.outcome)
}

/// Every `install_caveat_noted` note of `outcome`.
fn caveats_of(outcome: &Outcome) -> Vec<&Outcome> {
    outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .filter(|link| link.code().as_str() == "install_caveat_noted")
        .collect()
}

/// A note's value `key` as a string.
fn text<'a>(note: &'a Outcome, key: &str) -> Option<&'a str> {
    note.value(key).and_then(Value::as_str)
}

/// A note's caveat, `path` and `commit_sha`.
type Described<'a> = (Option<&'a str>, Option<&'a str>, Option<&'a str>);

/// Each note's caveat, `path` and `commit_sha`.
fn described<'a>(notes: &[&'a Outcome]) -> Vec<Described<'a>> {
    notes
        .iter()
        .map(|&note| {
            (
                text(note, "install_caveat"),
                text(note, "path"),
                text(note, "commit_sha"),
            )
        })
        .collect()
}

/// The code of a note's first cause.
fn cause_code(note: &Outcome) -> Option<&str> {
    note.causes()
        .first()
        .map(|link| link.outcome().code().as_str())
}

/// The paths the root's `leftovers` lists.
fn leftover_paths(host: &FakeHost, root: &Path) -> BTreeSet<String> {
    let leftovers = run(host, &["leftovers", "--root", word(root)]);
    assert_eq!(code(&leftovers), "install_command_done", "{leftovers:?}");
    leftovers.members["leftovers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["path"].as_str())
        .map(str::to_owned)
        .collect()
}

/// The renamed program files the root's `leftovers` lists, by their path.
fn leftover_renamed(host: &FakeHost, root: &Path) -> BTreeSet<String> {
    leftover_paths(host, root)
        .into_iter()
        .filter(|path| path.contains(".old-") || path.contains(".rolledback-"))
        .collect()
}

/// The program files an operation of `ms` renamed aside (`<file>.old-<ms>`) directly in
/// `runtime\` and `tools\`, by their path.
fn own_files(root: &Path, ms: u64) -> BTreeSet<String> {
    let suffix = format!(".old-{ms}");
    ["runtime", "tools"]
        .iter()
        .flat_map(|half| {
            fs::read_dir(root.join(half))
                .expect("a program folder")
                .flatten()
                .map(|entry| entry.path())
        })
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(&suffix))
        })
        .map(|path| super::files::plain(&fs::canonicalize(&path).expect("a canonical path")))
        .collect()
}

/// Makes `link` a junction to `target` (mklink takes plain paths, not the canonical form); the gate of
/// External runners E3 makes its own with it.
pub(super) fn junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("run mklink");
    assert!(
        made.status.success(),
        "make the junction: {}",
        String::from_utf8_lossy(&made.stderr)
    );
}

// t1: the ten kept builds listed last stay; the live build and its rollback targets beyond them
// too; an older one is set aside and goes, folder and entry; a folder an earlier update set aside
// goes; entries whose folder is gone are dropped and noted.
#[test]
fn instkeep_t1_the_ten_newest_builds_stay_and_the_live_one_and_its_rollback_targets_beyond_them() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "builds", &host);
    // Eleven kept builds listed after C1 and C2, though their entries name operations before
    // every one of the fake clock (the listing's order ranks them), and three entries whose folder
    // is gone.
    for index in 0..11 {
        keep_build(&root, &neutral(index), EARLIER + index, true);
    }
    let missing = (100..103).map(neutral).collect::<Vec<_>>();
    for (offset, commit) in (0..).zip(&missing) {
        keep_build(&root, commit, EARLIER + 50 + offset, false);
    }
    // A folder an earlier update set aside and could not remove: `leftovers` lists it.
    let earlier = set_aside(&neutral(90), EARLIER);
    renamed(&root, &format!("{earlier}/runtime/neutral.bin"));
    let before = leftover_paths(&host, &root);
    assert!(before.contains(&plain_below(&root, &earlier)), "{before:?}");

    let applied = update(&host, &root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    // The ten listed last stay, and beyond them C2 (live) and C1 (the build it replaced); the
    // first neutral build goes, folder and entry; the entries without a folder are dropped.
    let mut expected = vec![C1.to_owned(), C2.to_owned()];
    expected.extend((1..11).map(neutral));
    assert_eq!(listed(&root), expected);
    assert!(!build_folder(&root, &neutral(0)).exists());
    for commit in &expected {
        assert!(build_folder(&root, commit).is_dir(), "{commit}");
    }
    let ms = super::journal::operation_ms(&operation_id(&applied)).expect("the update's ms");
    let aside = set_aside(&neutral(0), ms);
    for relative in [&aside, &earlier] {
        assert!(!below(&root, relative).exists(), "{relative}");
    }
    let noted = notes(&applied);
    assert_eq!(noted.len(), 1, "{applied:?}");
    assert_eq!(
        text(noted[0], "install_caveat"),
        Some("build_folder_missing")
    );
    assert_eq!(text(noted[0], "operation"), Some("install_update_apply"));
    assert_eq!(noted[0].value("count"), Some(&json!(3)));
    assert_eq!(noted[0].value("names"), Some(&json!(missing)));
    let journal = journal_of(&root, &operation_id(&applied));
    let prune = prune_step(&journal);
    assert_eq!(prune["state"], "done", "{journal}");
    assert_eq!(
        journal["steps"].as_array().and_then(|steps| steps.last()),
        Some(&prune),
        "the last step"
    );
    assert_eq!(prune["evidence"]["protected"], json!([C1, C2]));
    assert_eq!(prune["evidence"]["builds_removed"], json!([neutral(0)]));
    assert_eq!(prune["evidence"]["builds_unlisted"], json!(missing));
    assert_eq!(
        set_of(&prune["evidence"]["folders_removed"]),
        [plain_below(&root, &aside), plain_below(&root, &earlier)]
            .into_iter()
            .collect::<BTreeSet<_>>()
    );
    assert_eq!(prune["evidence"]["left"], json!([]));
    assert_eq!(journal["result"]["code"], "install_command_done");

    // A second update, to C3, listed last: C1 is neither live nor the build C3 replaced, and
    // beyond the ten listed last; an undo of this update makes C2 live again, whose rollback
    // target it is: it stays. The first neutral build left is beyond them and goes.
    stage(&host, temp.path(), &root, &BuildSpec::new(C3));
    let applied = update(&host, &root, C3);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    let mut expected = vec![C1.to_owned(), C2.to_owned()];
    expected.extend((2..11).map(neutral));
    expected.push(C3.to_owned());
    assert_eq!(listed(&root), expected);
    for commit in &expected {
        assert!(build_folder(&root, commit).is_dir(), "{commit}");
    }
    assert!(!build_folder(&root, &neutral(1)).exists());
    let prune = prune_step(&journal_of(&root, &operation_id(&applied)));
    assert_eq!(prune["evidence"]["protected"], json!([C1, C2, C3]));
    assert_eq!(prune["evidence"]["builds_removed"], json!([neutral(1)]));
    assert!(notes(&applied).is_empty(), "{applied:?}");
}

// t2: the renamed program files of the update and of the newest operation before it stay, every
// other one goes, and `leftovers` lists exactly what stayed.
#[test]
fn instkeep_t2_the_renamed_program_files_of_the_two_newest_operations_stay() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "files", &host);
    let journalled = operations(&root);
    assert_eq!(
        journalled.len(),
        2,
        "the adopt and the stage: {journalled:?}"
    );
    let (adopted, staged) = (journalled[0], journalled[1]);
    // Two stamps before every journal, each an operation of its own; one of the adopt; one that
    // falls after the stage, the stage's.
    let goes = [
        format!("runtime/actingctl.exe.old-{}", adopted - 7),
        format!("tools/actingledger.exe.rolledback-{}", adopted - 3),
        format!("tools/actingwatch.exe.old-{adopted}"),
    ];
    let stays = format!(
        "runtime/actingcommand-actingd.exe.rolledback-{}",
        staged + 1
    );
    for relative in goes.iter().chain([&stays]) {
        renamed(&root, relative);
    }

    let applied = update(&host, &root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    let ms = super::journal::operation_ms(&operation_id(&applied)).expect("the update's ms");
    let own = own_files(&root, ms);
    assert!(!own.is_empty(), "the update renamed the files it replaced");
    for relative in &goes {
        assert!(!below(&root, relative).exists(), "{relative}");
    }
    assert!(below(&root, &stays).is_file());
    let prune = prune_step(&journal_of(&root, &operation_id(&applied)));
    assert_eq!(
        set_of(&prune["evidence"]["files_removed"]),
        goes.iter()
            .map(|relative| plain_below(&root, relative))
            .collect::<BTreeSet<_>>()
    );
    assert!(notes(&applied).is_empty(), "{applied:?}");
    // `leftovers` lists what stayed: the update's own files and the stage's, none removed.
    let mut stayed = own;
    stayed.insert(plain_below(&root, &stays));
    assert_eq!(leftover_renamed(&host, &root), stayed);
}

// t3: a file and a build a running process's image is or lies below stay, noted; the update
// stands.
#[test]
fn instkeep_t3_what_a_running_process_holds_stays_and_the_update_stands() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "held", &host);
    let adopted = operations(&root)[0];
    for index in 0..11 {
        keep_build(&root, &neutral(index), LATER + index, true);
    }
    // Four operations' files: the adopt's stays; two older ones go, but the image a process runs.
    let held = format!("tools/actinglab-mcp.exe.old-{}", adopted - 7);
    let goes = [
        format!("runtime/actingctl.exe.old-{}", adopted - 7),
        format!("tools/actingledger.exe.old-{}", adopted - 9),
    ];
    for relative in goes.iter().chain([&held]) {
        renamed(&root, relative);
    }
    renamed(&root, &format!("tools/actingwatch.exe.old-{adopted}"));
    let in_build = format!("install/builds/{}/tools/actinglab.exe", neutral(0));
    host.processes.borrow_mut().extend([
        RunningImage {
            pid: 4_100,
            path: plain_below(&root, &held),
            mcp_serve: true,
            parent_pid: None,
        },
        RunningImage {
            pid: 4_200,
            path: plain_below(&root, &in_build),
            mcp_serve: false,
            parent_pid: None,
        },
    ]);

    let applied = update(&host, &root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert!(below(&root, &held).is_file());
    for relative in &goes {
        assert!(!below(&root, relative).exists(), "{relative}");
    }
    assert!(build_folder(&root, &neutral(0)).is_dir());
    assert!(listed(&root).contains(&neutral(0)));
    let noted = notes(&applied);
    let held_notes = noted
        .iter()
        .map(|note| {
            (
                text(note, "install_caveat"),
                text(note, "path").map(str::to_owned),
                text(note, "commit_sha"),
            )
        })
        .collect::<Vec<_>>();
    let folder = format!("install/builds/{}", neutral(0));
    assert_eq!(
        held_notes,
        [
            (
                Some("prune_item_held"),
                Some(plain_below(&root, &folder)),
                Some(neutral(0).as_str()),
            ),
            (
                Some("prune_item_held"),
                Some(plain_below(&root, &held)),
                None
            ),
        ]
    );
    // `leftovers` lists the held file as held.
    let leftovers = run(&host, &["leftovers", "--root", word(&root)]);
    let row = leftovers.members["leftovers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["path"].as_str() == Some(plain_below(&root, &held).as_str()))
        .cloned()
        .unwrap_or_else(|| panic!("the held file is listed: {leftovers:?}"));
    assert_eq!(row["held"], true, "{row}");
}

// t4: a file whose removal fails stays, noted with the OS failure; a build folder that holds a
// junction, and one that is one, stay, noted, nothing behind them touched; the update stands.
#[test]
fn instkeep_t4_a_failed_removal_and_a_junction_leave_what_they_hold_and_the_update_stands() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "linked", &host);
    let adopted = operations(&root)[0];
    // Thirteen neutral builds: beyond the ten listed last, 2 goes, 1 is a junction and 0 holds one.
    for index in 0..13 {
        keep_build(&root, &neutral(index), LATER + index, index != 1);
    }
    let elsewhere = temp.path().join("elsewhere");
    let elsewhere_too = temp.path().join("elsewhere-too");
    for folder in [&elsewhere, &elsewhere_too] {
        fs::create_dir_all(folder).expect("a folder elsewhere");
        fs::write(folder.join("kept.bin"), b"kept elsewhere").expect("a file elsewhere");
    }
    let link = build_folder(&root, &neutral(0))
        .join("runtime")
        .join("link");
    junction(&link, &elsewhere);
    junction(&build_folder(&root, &neutral(1)), &elsewhere_too);
    // A renamed file of an operation beyond the newest two, held open without sharing its
    // deletion; the adopt's file stays.
    renamed(&root, &format!("tools/actingwatch.exe.old-{adopted}"));
    let locked = renamed(&root, &format!("runtime/actingctl.exe.old-{}", adopted - 7));
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(&locked)
        .expect("hold the file open");

    let applied = update(&host, &root, C2);
    drop(handle);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert!(locked.is_file(), "the file whose removal failed stays");
    assert!(!build_folder(&root, &neutral(2)).exists());
    assert!(
        build_folder(&root, &neutral(0))
            .join("runtime")
            .join("neutral.bin")
            .is_file()
    );
    assert!(fs::symlink_metadata(&link).is_ok(), "the junction stays");
    assert!(fs::symlink_metadata(build_folder(&root, &neutral(1))).is_ok());
    for folder in [&elsewhere, &elsewhere_too] {
        assert!(folder.join("kept.bin").is_file(), "{}", folder.display());
    }
    let listing = listed(&root);
    assert!(listing.contains(&neutral(0)) && listing.contains(&neutral(1)));
    assert!(!listing.contains(&neutral(2)));
    let noted = notes(&applied);
    let seen = noted
        .iter()
        .map(|note| {
            (
                text(note, "install_caveat"),
                text(note, "path").map(str::to_owned),
                text(note, "commit_sha"),
                cause_code(note),
            )
        })
        .collect::<Vec<_>>();
    let linked_folder = format!("install/builds/{}", neutral(1));
    let linked_inside = format!("install/builds/{}/runtime/link", neutral(0));
    let locked_relative = format!("runtime/actingctl.exe.old-{}", adopted - 7);
    assert_eq!(
        seen,
        [
            (
                Some("prune_build_linked"),
                Some(plain_below(&root, &linked_folder)),
                Some(neutral(1).as_str()),
                None,
            ),
            (
                Some("prune_build_linked"),
                Some(plain_below(&root, &linked_inside)),
                Some(neutral(0).as_str()),
                None,
            ),
            (
                Some("prune_item_failed"),
                Some(plain_below(&root, &locked_relative)),
                None,
                Some("foreign_os_error"),
            ),
        ]
    );
}

/// A root crowded beyond both limits: eleven neutral builds listed after C1 and C2, an entry whose
/// folder is gone, and renamed program files of four operations (the adopt's, two before every
/// journal, and the update's to come), of which `beyond` are those of the two oldest.
struct Crowded {
    root: PathBuf,
    beyond: Vec<PathBuf>,
}

fn crowded(base: &Path, name: &str, host: &FakeHost, target: &BuildSpec) -> Crowded {
    let root = prepared_with(base, name, host, target);
    let adopted = operations(&root)[0];
    for index in 0..11 {
        keep_build(&root, &neutral(index), LATER + index, true);
    }
    keep_build(&root, &neutral(100), LATER + 50, false);
    renamed(&root, &format!("tools/actingwatch.exe.old-{adopted}"));
    let beyond = [
        format!("runtime/actingctl.exe.old-{}", adopted - 7),
        format!("tools/actingledger.exe.rolledback-{}", adopted - 9),
    ]
    .iter()
    .map(|relative| renamed(&root, relative))
    .collect();
    Crowded { root, beyond }
}

/// Asserts that nothing of `crowded` was pruned by the operation `id` (`label` the case): every
/// entry listed, every folder and file there, no `prune` step.
fn assert_unpruned(crowded: &Crowded, id: &str, label: &str) {
    let listing = listed(&crowded.root);
    assert!(listing.contains(&neutral(0)), "{label}: {listing:?}");
    assert!(listing.contains(&neutral(100)), "{label}: {listing:?}");
    assert!(build_folder(&crowded.root, &neutral(0)).is_dir(), "{label}");
    for path in &crowded.beyond {
        assert!(path.is_file(), "{label}: {}", path.display());
    }
    let journal = journal_of(&crowded.root, id);
    assert_eq!(prune_step(&journal), Value::Null, "{label}: {journal}");
}

/// Asserts that `crowded` was pruned (`label` the case).
fn assert_pruned(crowded: &Crowded, label: &str) {
    let listing = listed(&crowded.root);
    assert!(!listing.contains(&neutral(0)), "{label}: {listing:?}");
    assert!(!listing.contains(&neutral(100)), "{label}: {listing:?}");
    assert!(
        !build_folder(&crowded.root, &neutral(0)).exists(),
        "{label}"
    );
    for path in &crowded.beyond {
        assert!(!path.exists(), "{label}: {}", path.display());
    }
}

// t5: an update refused after it opened, one rolled back by itself and one interrupted remove
// nothing; `resume` of the interrupted one prunes.
#[test]
fn instkeep_t5_an_update_refused_rolled_back_or_interrupted_removes_nothing() {
    let temp = TempDir::new().expect("tempdir");

    // Refused after it opened: the target's ledger verification fails.
    let host = FakeHost::new(&temp.path().join("work-refused"));
    let mut target = BuildSpec::new(C2);
    for half in [&mut target.runtime, &mut target.tools] {
        half.speaks["ledger"] = json!([4, 4]);
    }
    let refused_root = crowded(temp.path(), "refused", &host, &target);
    host.programs.verify_exit.set(1);
    let refused = update(&host, &refused_root.root, C2);
    host.programs.verify_exit.set(0);
    assert_eq!(code(&refused), "install_command_refused", "{refused:?}");
    assert_eq!(
        refused.outcome.value("install_refusal"),
        Some(&json!("ledger_verify_failed"))
    );
    // The refusal names no operation: the newest journal is the update's.
    let newest = operations(&refused_root.root)
        .last()
        .copied()
        .expect("the update's journal");
    let id = super::journal::operation_id(newest);
    assert_eq!(
        journal_of(&refused_root.root, &id)["kind"],
        "update",
        "{refused:?}"
    );
    assert_unpruned(&refused_root, &id, "refused");

    // Rolled back by itself: a fail-class check after the new start.
    let host = FakeHost::new(&temp.path().join("work-rolled"));
    let rolled = crowded(temp.path(), "rolled", &host, &BuildSpec::new(C2));
    host.runtime.boot(&["node.a"]);
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    let answer = composite(&host, &rolled.root);
    assert_eq!(code(&answer), "install_command_refused", "{answer:?}");
    assert_eq!(
        answer.outcome.value("install_refusal"),
        Some(&json!("deploy_rolled_back"))
    );
    assert_unpruned(&rolled, &operation_id(&answer), "rolled back");

    // Interrupted after its first step: nothing pruned until `resume` ends it.
    let host = FakeHost::new(&temp.path().join("work-stopped"));
    let stopped_root = crowded(temp.path(), "stopped", &host, &BuildSpec::new(C2));
    host.crash_after.set(Some(1));
    let stopped = update(&host, &stopped_root.root, C2);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    assert_unpruned(&stopped_root, &id, "interrupted");
    let resumed = run(
        &host,
        &[
            "resume",
            "--root",
            word(&stopped_root.root),
            "--operation",
            id.as_str(),
        ],
    );
    assert_eq!(code(&resumed), "install_command_done", "{resumed:?}");
    assert_pruned(&stopped_root, "resumed");
    assert_eq!(
        prune_step(&journal_of(&stopped_root.root, &id))["state"],
        "done"
    );
}

// t6: names that are no renamed program file or kept build's folder, a program folder's
// subfolders, the root, `install\` and the state root are not touched.
#[test]
fn instkeep_t6_names_that_are_not_the_installers_to_remove_are_not_touched() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "names", &host);
    let state_root = temp.path().join("names-state");
    // Renamed program files of three operations before every journal: the newest of them stays
    // beside the update's, the two older go.
    let goes = [
        "runtime/actingctl.exe.old-100",
        "tools/actingledger.exe.rolledback-200",
    ];
    let stays = "tools/actingwatch.exe.old-300";
    for relative in goes.iter().chain([&stays]) {
        renamed(&root, relative);
    }
    // As old, but no renamed program file of a program folder.
    let untouched = [
        "runtime/actingctl.exe.old-20261026-0832",
        "runtime/.old-100",
        "runtime/actingctl.exe.old-100x",
        "runtime/actingctl.exe.old-",
        "runtime/actingctl.exe.abandoned-100",
        "runtime/actingd.config.json.prev-100",
        "runtime/folder.old-100/inner.bin",
        "tools/platform-tools/adb.exe.old-100",
        "actingctl.exe.old-100",
        "install/actingctl.exe.old-100",
    ];
    for relative in untouched {
        renamed(&root, relative);
    }
    fs::write(state_root.join("ledger.old-100"), b"the state root's").expect("a state file");
    // Kept builds: eleven neutral ones, so that the oldest goes; and folders that are no kept
    // build's: a name that is no commit, a build set aside, a commit no entry lists, and a listed
    // entry whose commit is not 40 lowercase hex digits.
    for index in 0..11 {
        keep_build(&root, &neutral(index), LATER + index, true);
    }
    let upper = neutral(60).to_uppercase();
    keep_build(&root, &upper, 1, true);
    let foreign = [
        "not-a-commit".to_owned(),
        format!("{}.rolledback-100", neutral(0)),
        neutral(70),
    ];
    for name in &foreign {
        renamed(&root, &format!("install/builds/{name}/kept.bin"));
    }
    let state_before = tree(&state_root);

    let applied = update(&host, &root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    for relative in goes {
        assert!(!below(&root, relative).exists(), "{relative}");
    }
    assert!(below(&root, stays).is_file());
    for relative in untouched {
        assert_eq!(
            fs::read(below(&root, relative)).ok(),
            Some(relative.as_bytes().to_vec()),
            "{relative}"
        );
    }
    assert!(
        !build_folder(&root, &neutral(0)).exists(),
        "the oldest goes"
    );
    assert!(build_folder(&root, &upper).join("runtime").is_dir());
    assert!(listed(&root).contains(&upper));
    for name in &foreign {
        assert!(
            below(&root, &format!("install/builds/{name}/kept.bin")).is_file(),
            "{name}"
        );
    }
    assert_eq!(tree(&state_root), state_before, "the state root untouched");
    assert!(notes(&applied).is_empty(), "{applied:?}");
}

// t7: while the running processes cannot be read nothing is removed, noted; the update stands.
#[test]
fn instkeep_t7_while_the_running_processes_cannot_be_read_nothing_is_removed() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let crowded = crowded(temp.path(), "unprobed", &host, &BuildSpec::new(C2));
    // The probe fails from the update's first step on.
    let fails = Rc::clone(&host.probe_fails);
    host.on_step
        .replace(Some(Box::new(move |_step: usize| fails.set(true))));

    let applied = update(&host, &crowded.root, C2);
    host.on_step.replace(None);
    host.probe_fails.set(false);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert!(build_folder(&crowded.root, &neutral(0)).is_dir());
    assert!(listed(&crowded.root).contains(&neutral(0)));
    for path in &crowded.beyond {
        assert!(path.is_file(), "{}", path.display());
    }
    // The entry whose folder is gone is dropped all the same: that removes nothing.
    assert!(!listed(&crowded.root).contains(&neutral(100)));
    let noted = notes(&applied);
    assert_eq!(noted.len(), 2, "{applied:?}");
    assert_eq!(
        text(noted[0], "install_caveat"),
        Some("build_folder_missing")
    );
    assert_eq!(text(noted[1], "install_caveat"), Some("prune_unprobed"));
    assert_eq!(
        noted[1].value("count"),
        Some(&json!(3)),
        "a build and two files"
    );
    assert_eq!(cause_code(noted[1]), Some("process_probe_failed"));
}

// t8: a composite update prunes last: after its start and its post-start check, and after the
// release of its hold when it releases it.
#[test]
fn instkeep_t8_a_composite_update_prunes_after_its_start_and_its_post_start_check() {
    let temp = TempDir::new().expect("tempdir");
    for (name, release) in [("held-after", false), ("released", true)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let crowded = crowded(temp.path(), name, &host, &BuildSpec::new(C2));
        if release {
            let path = crowded.root.join("actingd.config.json");
            let mut config: Value =
                serde_json::from_slice(&fs::read(&path).expect("the configuration")).expect("JSON");
            config["install"] = json!({"hold_after_start": false});
            write_json(&path, &config);
        }
        host.runtime.boot(&["node.a"]);
        let applied = composite(&host, &crowded.root);
        assert_eq!(
            code(&applied),
            "install_command_done",
            "{name}: {applied:?}"
        );
        assert_pruned(&crowded, name);
        let kinds = step_kinds(&journal_of(&crowded.root, &operation_id(&applied)));
        let at = |kind: &str| kinds.iter().position(|found| found == kind);
        assert_eq!(at("prune"), Some(kinds.len() - 1), "{name}: {kinds:?}");
        assert!(
            at("start").is_some() && at("start") < at("post_check"),
            "{name}: {kinds:?}"
        );
        let before_prune = if release {
            "release_hold"
        } else {
            "post_check"
        };
        assert_eq!(at(before_prune), Some(kinds.len() - 2), "{name}: {kinds:?}");
    }
}

// t9: after a prune, the undo of the update makes the build before it live again, its program
// files whole; the listing is written back as it was before the update.
#[test]
fn instkeep_t9_after_a_prune_the_undo_of_the_update_restores_the_build_before_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let crowded = crowded(temp.path(), "undone", &host, &BuildSpec::new(C2));
    let applied = update(&host, &crowded.root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert_pruned(&crowded, "updated");
    assert_eq!(root_build(&crowded.root).as_deref(), Some(C2));

    let undone = undo(&host, &crowded.root, &operation_id(&applied));
    assert_eq!(code(&undone), "install_command_done", "{undone:?}");
    assert_eq!(
        root_build(&crowded.root).as_deref(),
        Some(C1),
        "the build before the update, whole"
    );
    assert_eq!(state_of(&crowded.root)["live"]["commit"], json!(C1));
    assert!(!crowded.root.join("install").join("current.json").exists());
    // The listing as it was before the update; the next update drops the entry it set aside.
    let listing = listed(&crowded.root);
    assert!(listing.contains(&neutral(0)), "{listing:?}");
    assert!(!build_folder(&crowded.root, &neutral(0)).exists());
}

// t10: after a prune, the rollback to the build the update replaced applies, journals no `prune`
// and removes nothing an update would.
#[test]
fn instkeep_t10_after_a_prune_the_rollback_to_the_build_replaced_applies_and_prunes_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let crowded = crowded(temp.path(), "rolled-back", &host, &BuildSpec::new(C2));
    let adopted = operations(&crowded.root)[0];
    let applied = update(&host, &crowded.root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert_pruned(&crowded, "updated");
    host.programs.ledger_head.set(150);
    // What an update would now remove: one more build listed puts the first neutral build left
    // beyond the ten listed last; a renamed file of an operation before every journal.
    keep_build(&crowded.root, &neutral(11), LATER + 11, true);
    let older = renamed(
        &crowded.root,
        &format!("runtime/actingctl.exe.old-{}", adopted - 11),
    );

    let rolled = rollback(&host, &crowded.root);
    assert_eq!(code(&rolled), "install_command_done", "{rolled:?}");
    assert_eq!(
        root_build(&crowded.root).as_deref(),
        Some(C1),
        "the build the update replaced, whole"
    );
    let journal = journal_of(&crowded.root, &operation_id(&rolled));
    assert_eq!(journal["kind"], "rollback", "{journal}");
    assert_eq!(prune_step(&journal), Value::Null, "{journal}");
    assert!(listed(&crowded.root).contains(&neutral(1)));
    assert!(build_folder(&crowded.root, &neutral(1)).is_dir());
    assert!(older.is_file());
    let noted = notes(&rolled);
    assert!(
        noted.iter().all(|note| !text(note, "install_caveat")
            .is_some_and(|caveat| PRUNE_CAVEATS.contains(&caveat))),
        "{rolled:?}"
    );
}

// t11: while `install\builds\` is a junction no build goes and no entry is dropped, noted; the
// renamed program files are pruned all the same.
#[test]
fn instkeep_t11_while_install_builds_is_a_junction_no_build_goes_and_the_listing_stays() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let crowded = crowded(temp.path(), "linked-builds", &host, &BuildSpec::new(C2));
    let builds = crowded.root.join("install").join("builds");
    let elsewhere = temp.path().join("builds-elsewhere");
    fs::rename(&builds, &elsewhere).expect("move the kept builds elsewhere");
    junction(&builds, &elsewhere);
    let before = listed(&crowded.root);
    assert!(before.contains(&neutral(100)), "{before:?}");

    let applied = update(&host, &crowded.root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert_eq!(listed(&crowded.root), before, "the listing stays");
    assert!(fs::symlink_metadata(&builds).is_ok(), "the junction stays");
    for index in 0..11 {
        assert!(
            elsewhere
                .join(neutral(index))
                .join("runtime")
                .join("neutral.bin")
                .is_file(),
            "{index}"
        );
    }
    let names = fs::read_dir(&elsewhere)
        .expect("the kept builds")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(
        names
            .iter()
            .all(|name| !name.contains(super::keep::SET_ASIDE)),
        "{names:?}"
    );
    for path in &crowded.beyond {
        assert!(!path.exists(), "{}", path.display());
    }
    let linked = plain_below(&crowded.root, "install/builds");
    assert_eq!(
        described(&notes(&applied)),
        [(Some("prune_build_linked"), Some(linked.as_str()), None)]
    );
    let prune = prune_step(&journal_of(&crowded.root, &operation_id(&applied)));
    assert_eq!(prune["evidence"]["builds_removed"], json!([]));
    assert_eq!(prune["evidence"]["builds_unlisted"], json!([]));
}

// t12: a program folder that is a junction is not entered, noted; the other one is pruned.
#[test]
fn instkeep_t12_a_program_folder_that_is_a_junction_is_not_entered() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let crowded = crowded(temp.path(), "linked-tools", &host, &BuildSpec::new(C2));
    let adopted = operations(&crowded.root)[0];
    // A file of the adopt in `runtime\` too, so that the newest operation before the update that
    // left a file there is the adopt.
    renamed(
        &crowded.root,
        &format!("runtime/actinglab.exe.old-{adopted}"),
    );
    let tools = crowded.root.join("tools");
    let elsewhere = temp.path().join("tools-elsewhere");
    fs::rename(&tools, &elsewhere).expect("move tools elsewhere");
    junction(&tools, &elsewhere);

    let applied = update(&host, &crowded.root, C2);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert!(fs::symlink_metadata(&tools).is_ok(), "the junction stays");
    // `runtime\`'s file of an operation before every journal goes; `tools\`' stay, behind it.
    let gone = format!("runtime/actingctl.exe.old-{}", adopted - 7);
    assert!(!below(&crowded.root, &gone).exists());
    for name in [
        format!("actingledger.exe.rolledback-{}", adopted - 9),
        format!("actingwatch.exe.old-{adopted}"),
    ] {
        assert!(elsewhere.join(&name).is_file(), "{name}");
    }
    let prune = prune_step(&journal_of(&crowded.root, &operation_id(&applied)));
    assert_eq!(
        prune["evidence"]["files_removed"],
        json!([plain_below(&crowded.root, &gone)])
    );
    let linked = plain_below(&crowded.root, "tools");
    assert_eq!(
        described(&notes(&applied)),
        [
            (Some("build_folder_missing"), None, None),
            (Some("prune_build_linked"), Some(linked.as_str()), None),
        ]
    );
}

// t13: with the clock set back before the operations that left renamed files, the update's own
// files stay, and the update, stopped right after its `prune`, is undone to the build before it.
#[test]
fn instkeep_t13_with_the_clock_set_back_the_updates_own_files_stay_and_its_undo_restores() {
    let temp = TempDir::new().expect("tempdir");
    let prune_n = prune_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "set-back", &host);
    let journalled = operations(&root);
    let (adopted, staged) = (journalled[0], journalled[1]);
    // Files of the adopt and of the stage, which both began after the clock the update reads.
    let later = [
        format!("tools/actingwatch.exe.old-{adopted}"),
        format!("runtime/actingctl.exe.rolledback-{}", staged + 1),
    ];
    for relative in &later {
        renamed(&root, relative);
    }
    host.set_clock(adopted - 1_000_000);
    host.crash_after.set(Some(prune_n));

    let stopped = update(&host, &root, C2);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    let ms = super::journal::operation_ms(&id).expect("the update's ms");
    assert!(ms < adopted, "the clock was set back: {ms} {adopted}");
    let prune = prune_step(&journal_of(&root, &id));
    assert_eq!(prune["state"], "done", "{prune}");
    assert_eq!(prune["evidence"]["files_removed"], json!([]), "{prune}");
    assert!(
        !own_files(&root, ms).is_empty(),
        "the update's own files stay"
    );
    for relative in &later {
        assert!(below(&root, relative).is_file(), "{relative}");
    }

    let undone = undo(&host, &root, &id);
    assert_eq!(code(&undone), "install_command_done", "{undone:?}");
    assert_eq!(
        root_build(&root).as_deref(),
        Some(C1),
        "the build before the update, whole"
    );
    assert!(own_files(&root, ms).is_empty(), "put back");
    assert!(!root.join("install").join("current.json").exists());
}

// t14: an update stopped right after its `prune` answers that step's notes once resumed, and the
// step does not run again.
#[test]
fn instkeep_t14_an_update_stopped_after_its_prune_answers_the_notes_when_resumed() {
    let temp = TempDir::new().expect("tempdir");
    let prune_n = prune_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let crowded = crowded(temp.path(), "resumed", &host, &BuildSpec::new(C2));
    let adopted = operations(&crowded.root)[0];
    let held = format!("runtime/actingctl.exe.old-{}", adopted - 7);
    host.processes.borrow_mut().push(RunningImage {
        pid: 4_300,
        path: plain_below(&crowded.root, &held),
        mcp_serve: false,
        parent_pid: None,
    });
    host.crash_after.set(Some(prune_n));

    let stopped = update(&host, &crowded.root, C2);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    assert_eq!(prune_step(&journal_of(&crowded.root, &id))["state"], "done");
    assert!(crowded.root.join("install").join("current.json").is_file());

    let resumed = run(
        &host,
        &[
            "resume",
            "--root",
            word(&crowded.root),
            "--operation",
            id.as_str(),
        ],
    );
    assert_eq!(code(&resumed), "install_command_done", "{resumed:?}");
    let ended = resumed
        .outcome
        .causes()
        .first()
        .map(|link| link.outcome())
        .unwrap_or_else(|| panic!("the update's own answer: {resumed:?}"));
    assert_eq!(ended.code().as_str(), "install_command_done", "{resumed:?}");
    assert_eq!(text(ended, "operation"), Some("install_update_apply"));
    let noted = caveats_of(ended);
    let path = plain_below(&crowded.root, &held);
    assert_eq!(
        described(&noted),
        [
            (Some("build_folder_missing"), None, None),
            (Some("prune_item_held"), Some(path.as_str()), None),
        ]
    );
    assert_eq!(noted[0].value("names"), Some(&json!([neutral(100)])));
    let kinds = step_kinds(&journal_of(&crowded.root, &id));
    assert_eq!(
        kinds.iter().filter(|kind| kind.as_str() == "prune").count(),
        1,
        "{kinds:?}"
    );
    assert!(!crowded.root.join("install").join("current.json").exists());
}
