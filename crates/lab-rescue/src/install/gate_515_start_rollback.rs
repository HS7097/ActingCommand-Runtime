// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 START-ROLLBACK (contracts/install-cli.md, "The return to the replaced
// configuration", "The Lab's rescue module", "No residue after a refusal"; the coordinator's work
// order of 12-16): a `config_replace` operation with a hold whose new file does not start returns
// to the file it replaced by itself, and `undo` keeps its pause step's record.
// - `start_rollback_515_t1_a_new_file_that_does_not_start_is_put_back_and_runs_again`: `instance
//   device` to a handset (the configuration swapped, then the binding file) whose new start exits:
//   both files put back in the reverse order, the binding file first, the Runtime started on the
//   file of before, the return's check `config` judged against that file's SHA-256, the hold's
//   global pause and instance pauses handed back; the answer (fix round 1) is `config_rolled_back`
//   caused by the new start's `runtime_start_failed` (its path the new start's log, its own cause
//   `exited_during_startup`), and says the file is back and the Runtime runs;
// - `start_rollback_515_t2_a_file_that_cannot_be_put_back_stops_there_and_starts_nothing`: the
//   configuration's kept copy gone, the binding file is put back and the configuration is not:
//   `install_operation_interrupted` caused by `swap_not_reversed`, nothing started, the hold kept,
//   the answer naming where it stopped and `op resume` (fix round 2: never `undo`); with the copy
//   back, `op resume` puts the configuration back, starts and hands the hold back
//   (`config_rolled_back`);
// - `start_rollback_515_t3_a_return_whose_start_ends_too_stops_with_the_hold_kept`: `instance add`
//   whose new start and the return's start both exit: the file of before in place, no Runtime,
//   the hold and its global pause kept, `next` naming `up` and `release-hold`; the return is tried
//   once;
// - `start_rollback_515_t4_release_hold_after_an_undo_hands_back_the_global_and_instance_pauses`:
//   the gap of 12-16: after that operation's `undo` and `up`, `release-hold <its reason>` hands back
//   the hold's global pause and each instance pause (before, the undo replaced the pause step's
//   record and the release answered `hold_not_owned`);
// - `start_rollback_515_t5_no_hold_a_start_left_running_and_an_update_are_as_before`: `up` (no
//   hold) whose start exits ends `runtime_start_failed` with nothing returned; a `config replace`
//   whose start is left running at its deadline returns nothing; a composite update whose new start
//   exits still rolls its build back behind the rollback gate (`deploy_rolled_back`).
// Fix round 1 (the coordinator's ruling of 12-16: the swaps put back in the reverse of the order
// they were swapped in):
// - `start_rollback_515_t6_a_binding_taken_away_is_put_back_after_the_configuration`: `instance
//   device` of a handset back to an emulator (the binding file swapped, then the configuration)
//   whose new start exits: the configuration put back first, then the binding file (the
//   `reverse_files` evidence names them in that order), both byte for byte the files of before, the
//   Runtime started on them, the hold handed back, the answer `config_rolled_back`.
// Fix round 2 (the coordinator's work order of 12-17 on the review of fix round 1):
// - `start_rollback_515_t7_a_refused_close_of_the_return_stays_unfinished_and_starts_nothing`: the
//   return's close refused (the process probe fails after it): the operation unfinished, both files
//   the new ones, nothing started, the hold kept, the answer `stopped_at` the close and `next`
//   `op resume` alone; the probe back, `op resume` makes the return (`config_rolled_back`);
// - `start_rollback_515_t8_a_rollback_record_without_its_return_is_not_a_return`: a crash between
//   the rollback record and the return's steps, then `op resume` whose start of the new files comes
//   ready: the operation's own end (`install_command_done`), no `rollback`, nothing put back.
// The machine is the fake host of `fixture.rs` with its fake Runtime, fake watchdog and fake
// clock: no device, no emulator, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{
    BuildSpec, C1, C2, FakeHost, FakeStart, code, live_root, run, sha256_hex, word, write_json,
};
use super::gate_421_inst5;
use super::gate_479_inst_h;
use super::host::Host;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";

fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

fn top_value<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
}

/// Whether `outcome` or one of its links, at any depth, has the code `code`.
fn has_code(outcome: &Value, code: &str) -> bool {
    outcome["code"] == code
        || outcome["causes"]
            .as_array()
            .is_some_and(|links| links.iter().any(|link| has_code(link, code)))
}

/// Whether `outcome` or one of its links, at any depth, has the `install_refusal` `refusal`.
fn has_refusal(outcome: &Value, refusal: &str) -> bool {
    outcome["values"]["install_refusal"] == refusal
        || outcome["causes"]
            .as_array()
            .is_some_and(|links| links.iter().any(|link| has_refusal(link, refusal)))
}

/// The `caused_by` link of `outcome` (one level down) whose `install_refusal` is `refusal`.
fn caused_by_refusal<'a>(outcome: &'a Value, refusal: &str) -> Option<&'a Value> {
    outcome["causes"].as_array()?.iter().find(|link| {
        link["relation"] == "caused_by" && link["values"]["install_refusal"] == refusal
    })
}

/// Fix round 1 (the coordinator's ruling of 12-16): `line` answers a return whose every step ran:
/// refused `config_rolled_back` naming the operation, caused by the new start's
/// `runtime_start_failed`, whose `path` is the new start's log (the answer's
/// `rollback.candidate.log`) and whose own cause is the start path's `exited_during_startup`.
fn assert_rolled_back(line: &Value) {
    assert_eq!(top_code(line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(line, "install_refusal"),
        "config_rolled_back",
        "{line}"
    );
    assert!(
        top_value(line, "install_operation_id").is_string(),
        "{line}"
    );
    let start_failed = caused_by_refusal(&line["outcome"], "runtime_start_failed")
        .unwrap_or_else(|| panic!("the new start's runtime_start_failed: {line}"));
    assert!(start_failed["values"]["path"].is_string(), "{line}");
    assert_eq!(
        start_failed["values"]["path"], line["rollback"]["candidate"]["log"],
        "{line}"
    );
    assert!(has_code(start_failed, "exited_during_startup"), "{line}");
}

/// The next `count` starts of the fake Runtime exit before they answer.
fn exits(host: &FakeHost, count: usize) {
    let mut starts = host.runtime.starts.borrow_mut();
    for _ in 0..count {
        starts.push_back(FakeStart::Exits { code: 3 });
    }
}

/// How many processes the fake Runtime spawned.
fn spawns(host: &FakeHost) -> usize {
    host.runtime
        .calls
        .borrow()
        .iter()
        .filter(|call| call.starts_with("spawn "))
        .count()
}

/// The reason of the global pause the fake Runtime shows.
fn global_reason(host: &FakeHost) -> Option<String> {
    host.runtime
        .global_pause
        .borrow()
        .as_ref()
        .map(|pause| pause.reason.as_str().to_owned())
}

/// The journal `operation_id` of `root`.
fn journal_named(root: &Path, operation_id: &str) -> Value {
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

/// Every journal of `root`, by operation id, oldest first.
fn journals(root: &Path) -> Vec<(String, Value)> {
    let directory = root.join("install").join("operations");
    let mut found = fs::read_dir(&directory)
        .expect("the journals")
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?.to_owned();
            id.starts_with("op-").then_some(id)
        })
        .collect::<Vec<_>>();
    found.sort();
    found
        .into_iter()
        .map(|id| {
            let journal = journal_named(root, &id);
            (id, journal)
        })
        .collect()
}

/// The one journal of `root` of kind `config_replace`: its id and its document.
fn config_journal(root: &Path) -> (String, Value) {
    let found = journals(root)
        .into_iter()
        .filter(|(_, journal)| journal["kind"] == "config_replace")
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 1, "one config_replace journal: {found:?}");
    found[0].clone()
}

/// The steps of `journal`.
fn steps_of(journal: &Value) -> Vec<Value> {
    journal["steps"].as_array().cloned().unwrap_or_default()
}

/// The first step of `journal` of `kind` that is (`rollback`) or is not an automatic return's.
fn step_of(journal: &Value, kind: &str, rollback: bool) -> Value {
    steps_of(journal)
        .into_iter()
        .find(|step| step["kind"] == kind && (step["intent"]["rollback"] == true) == rollback)
        .unwrap_or_else(|| panic!("a {kind} step (rollback {rollback}): {journal}"))
}

/// The swap step of `journal` of the configuration (`configuration`) or of the binding file.
fn swap_of(journal: &Value, configuration: bool) -> Value {
    steps_of(journal)
        .into_iter()
        .find(|step| step["kind"] == "swap_file" && (step["target"] == CONFIG) == configuration)
        .unwrap_or_else(|| panic!("the swap step: {journal}"))
}

/// The row `id` of a post-start check's evidence.
fn row_of(evidence: &Value, id: &str) -> Value {
    evidence["checks"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("the row {id}: {evidence}"))
}

/// The rows of the private binding file of `root`'s state root (its one `.json` file); none when
/// there is none.
fn binding_rows(root: &Path) -> Vec<Value> {
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured state root");
    let Ok(entries) = fs::read_dir(state_root.join("private")) else {
        return Vec::new();
    };
    let files = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    match files.as_slice() {
        [] => Vec::new(),
        [file] => {
            let document: Value =
                serde_json::from_slice(&fs::read(file).expect("the private file")).expect("JSON");
            document["bindings"].as_array().cloned().unwrap_or_default()
        }
        more => panic!("one private file: {more:?}"),
    }
}

/// The configuration of `root` as bytes.
fn config_bytes(root: &Path) -> Vec<u8> {
    fs::read(root.join(CONFIG)).expect("the configuration")
}

// A new file that does not start: `instance device neutral.b` to a handset swaps the configuration,
// then the binding file; both starts of the new file exit. The return puts the binding file back
// first, then the configuration, starts the Runtime on the file of before, judges `config` against
// that file and hands the hold back.
#[test]
fn start_rollback_515_t1_a_new_file_that_does_not_start_is_put_back_and_runs_again() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_479_inst_h::running(temp.path(), "returned", &host);
    let old = config_bytes(&root);
    let old_sha256 = format!("sha256:{}", sha256_hex(&old));
    assert!(binding_rows(&root).is_empty());
    exits(&host, 2);

    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        gate_479_inst_h::to_handset(json!({})),
    );
    assert_eq!(exit, 1, "{line}");
    // Fix round 1: every step of the return ran, so `config_rolled_back`, caused by the new start's
    // `runtime_start_failed` (its log, its `exited_during_startup`).
    assert_rolled_back(&line);

    // The answer says what happened: the new file did not start (its code and log), the file of
    // before is back, a Runtime runs, the hold is handed back.
    let rollback = &line["rollback"];
    assert_eq!(rollback["to"], json!(old_sha256), "{line}");
    assert_eq!(
        rollback["candidate"]["failure"]["outcome"]["code"], "exited_during_startup",
        "{line}"
    );
    assert!(
        rollback["candidate"]["log"]
            .as_str()
            .is_some_and(|log| log.ends_with(".log")),
        "{line}"
    );
    assert_eq!(rollback["config_restored"], json!(true), "{line}");
    assert_eq!(rollback["runtime_running"], json!(true), "{line}");
    assert_eq!(rollback["released"], json!(true), "{line}");
    assert_eq!(line["hold"]["kept"], json!(false), "{line}");

    // Both files are the ones of before; the new configuration is kept aside.
    assert_eq!(config_bytes(&root), old);
    assert!(binding_rows(&root).is_empty(), "the binding file put back");
    assert!(
        fs::read_dir(&root)
            .expect("the root")
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().contains(".abandoned-")),
        "the new file kept aside"
    );

    // The journal: the rollback record, and the swaps put back in the reverse order, the binding
    // file first.
    let (_, journal) = config_journal(&root);
    assert_eq!(journal["rollback"]["to"], json!(old_sha256), "{journal}");
    assert!(
        journal["rollback"]["reversed_at_unix_ms"].is_u64(),
        "{journal}"
    );
    let reversal = step_of(&journal, "reverse_files", true);
    assert_eq!(reversal["state"], "done", "{reversal}");
    let put_back = reversal["evidence"]["put_back"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(put_back.len(), 2, "{reversal}");
    assert_eq!(
        put_back[0],
        swap_of(&journal, false)["target"],
        "{reversal}"
    );
    assert_eq!(put_back[1], CONFIG, "{reversal}");
    for configuration in [false, true] {
        assert_eq!(
            swap_of(&journal, configuration)["state"],
            "undone",
            "{journal}"
        );
    }

    // The return's checks judged `config` against the file it put back, not the new one.
    let checked = step_of(&journal, "post_check", true);
    assert_eq!(checked["evidence"]["failed"], json!([]), "{checked}");
    let config_row = row_of(&checked["evidence"], "config");
    assert_eq!(config_row["result"], "pass", "{config_row}");
    assert_eq!(
        config_row["values"]["at_begin"], journal["inputs"]["replaced_sha256"],
        "{config_row}"
    );
    assert_ne!(
        config_row["values"]["at_begin"], journal["inputs"]["config_sha256"],
        "{config_row}"
    );

    // Two starts of the new file, one on the file of before; every pause of the hold handed back.
    assert_eq!(spawns(&host), 3, "{:?}", host.runtime.calls.borrow());
    assert!(host.runtime.running.get());
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}");
    }
    assert_eq!(global_reason(&host), None);
}

// A file that cannot be put back: once the new start is recorded (step 7: the pause, the close, two
// stages, two swaps, the start), another hand moves the configuration's kept copy away. The binding
// file, put back first, is back; the configuration is not, and the return stops there.
#[test]
fn start_rollback_515_t2_a_file_that_cannot_be_put_back_stops_there_and_starts_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_479_inst_h::running(temp.path(), "stopped", &host);
    let old = config_bytes(&root);
    exits(&host, 2);
    let watched = root.clone();
    *host.on_step.borrow_mut() = Some(Box::new(move |n| {
        if n != 7 {
            return;
        }
        let (_, journal) = config_journal(&watched);
        if steps_of(&journal)[n - 1]["kind"] != "start" {
            return;
        }
        let kept = watched.join(
            swap_of(&journal, true)["intent"]["old"]
                .as_str()
                .expect("the kept copy"),
        );
        if kept.exists() {
            fs::rename(&kept, kept.with_extension("elsewhere")).expect("move the kept copy");
        }
    }));

    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        gate_479_inst_h::to_handset(json!({})),
    );
    host.on_step.replace(None);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert!(has_refusal(&line["outcome"], "swap_not_reversed"), "{line}");
    let id = line["operation_id"]
        .as_str()
        .unwrap_or_else(|| panic!("the operation: {line}"))
        .to_owned();
    assert_eq!(line["rollback"]["config_restored"], json!(false), "{line}");
    assert_eq!(line["rollback"]["runtime_running"], json!(false), "{line}");
    assert_eq!(
        line["rollback"]["stopped_at"]["kind"], "reverse_files",
        "{line}"
    );
    assert_eq!(line["hold"]["kept"], json!(true), "{line}");
    let reason = line["hold"]["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("the hold's reason: {line}"))
        .to_owned();
    assert_eq!(
        line["next"]["resume"],
        json!(["op", "resume", id]),
        "{line}"
    );
    // Fix round 2: never `undo` from a stopped return.
    assert!(line["next"].get("undo").is_none(), "{line}");

    // Nothing started; the Runtime stays stopped, the hold on its instances; the operation stays
    // unfinished.
    assert_eq!(spawns(&host), 2, "{:?}", host.runtime.calls.borrow());
    assert!(!host.runtime.running.get());
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(
            host.runtime.pause_of(alias).as_deref(),
            Some(reason.as_str()),
            "{alias}"
        );
    }
    assert!(root.join("install").join("current.json").is_file());
    // The binding file was put back first; the configuration, its copy gone, is the new one.
    assert!(binding_rows(&root).is_empty(), "the binding file put back");
    assert_ne!(config_bytes(&root), old);
    let journal = journal_named(&root, &id);
    assert_eq!(swap_of(&journal, false)["state"], "undone", "{journal}");
    assert_eq!(swap_of(&journal, true)["state"], "done", "{journal}");

    // The copy back, `op resume` puts the configuration back, starts and hands the hold back; every
    // step of the return ran then (fix round 1: `config_rolled_back`).
    let kept = root.join(
        swap_of(&journal, true)["intent"]["old"]
            .as_str()
            .expect("the kept copy"),
    );
    let moved = kept.with_extension("elsewhere");
    fs::rename(moved, kept).expect("the kept copy back");
    let (resumed, exit) =
        gate_479_inst_h::rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(exit, 1, "{resumed}");
    assert_rolled_back(&resumed);
    assert_eq!(
        resumed["rollback"]["config_restored"],
        json!(true),
        "{resumed}"
    );
    assert_eq!(resumed["rollback"]["released"], json!(true), "{resumed}");
    assert_eq!(config_bytes(&root), old);
    assert_eq!(spawns(&host), 3);
    assert!(host.runtime.running.get());
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}");
    }
}

// The return's own start ends too: `instance add` of an emulator on the restart path, all four
// starts exit (two of the new file, two of the file of before). The operation stops with the file
// of before in place, no Runtime, the hold and its global pause kept, and returns only once.
#[test]
fn start_rollback_515_t3_a_return_whose_start_ends_too_stops_with_the_hold_kept() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "ends-too", &host);
    let old = config_bytes(&root);
    exits(&host, 4);

    let (line, exit) = gate_421_inst5::add(&host, &root, gate_421_inst5::ADDED, 2);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "runtime_start_failed",
        "{line}"
    );
    let reason = line["hold"]["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("the hold's reason: {line}"))
        .to_owned();
    assert_eq!(line["hold"]["kept"], json!(true), "{line}");
    assert_eq!(line["rollback"]["config_restored"], json!(true), "{line}");
    assert_eq!(line["rollback"]["runtime_running"], json!(false), "{line}");
    assert_eq!(line["rollback"]["released"], json!(false), "{line}");
    assert_eq!(
        line["rollback"]["candidate"]["failure"]["outcome"]["code"], "exited_during_startup",
        "{line}"
    );
    assert_eq!(line["next"]["start"], json!(["up"]), "{line}");
    assert_eq!(
        line["next"]["release_hold"],
        json!(["release-hold", reason]),
        "{line}"
    );

    assert_eq!(config_bytes(&root), old, "the file of before in place");
    assert_eq!(spawns(&host), 4, "the return is tried once");
    assert!(!host.runtime.running.get());
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(
            host.runtime.pause_of(alias).as_deref(),
            Some(reason.as_str()),
            "{alias}"
        );
    }
    assert_eq!(global_reason(&host), Some(reason));
    let (_, journal) = config_journal(&root);
    assert!(journal["finished_at_unix_ms"].is_u64(), "{journal}");
    assert_eq!(
        step_of(&journal, "release_hold", true)["state"],
        "planned",
        "{journal}"
    );
}

// The gap of 12-16: the operation above, then its `undo`, `up` and `release-hold <its reason>`. The
// undo keeps the pause step's record whole, so the release hands back the hold's global pause and
// each instance pause.
#[test]
fn start_rollback_515_t4_release_hold_after_an_undo_hands_back_the_global_and_instance_pauses() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "undone", &host);
    host.runtime.registers_at_start.borrow_mut().clear();
    exits(&host, 4);
    let (line, exit) = gate_421_inst5::add(&host, &root, gate_421_inst5::ADDED, 2);
    assert_eq!(exit, 1, "{line}");
    let reason = line["hold"]["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("the hold's reason: {line}"))
        .to_owned();
    let (id, _) = config_journal(&root);

    let (undone, exit) = gate_479_inst_h::rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    let pause = step_of(&journal_named(&root, &id), "pause", false);
    assert_eq!(pause["state"], "undone", "{pause}");
    assert_eq!(pause["evidence"]["kept"], json!([]), "{pause}");
    assert_eq!(
        pause["evidence"]["own_pauses"]["reason"],
        json!(reason),
        "{pause}"
    );
    assert!(
        pause["evidence"]["own_pauses"]["global"].is_u64(),
        "{pause}"
    );

    let (up, exit) = gate_479_inst_h::rescue_line(&host, &root, "up", json!({}));
    assert_eq!(exit, 0, "{up}");
    assert!(host.runtime.running.get());
    assert_eq!(global_reason(&host).as_deref(), Some(reason.as_str()));

    let (released, exit) =
        gate_479_inst_h::rescue_line(&host, &root, "release-hold", json!({"reason": reason}));
    assert_eq!(exit, 0, "{released}");
    assert_eq!(top_code(&released), "install_command_done", "{released}");
    assert_eq!(top_value(&released, "count"), &json!(2), "{released}");
    assert_eq!(
        released["release"]["global_resumed"],
        json!(true),
        "{released}"
    );
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}");
    }
    assert_eq!(global_reason(&host), None);
}

/// A root whose live build is C1, adopted, its Runtime running `neutral.a`.
fn adopted(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    host.runtime.boot(&["neutral.a"]);
    root
}

/// A root as `actingctl install`'s composite takes one (`gate_454_postcheck.rs`'s `deploy_root`):
/// the live build C1, adopted, the hold released after a start, C2 staged, a start of C1 logged
/// after the adopt; its Runtime running `node.a`.
fn deploy_root(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let path = root.join(CONFIG);
    let mut config: Value = serde_json::from_slice(&config_bytes(&root)).expect("JSON");
    config["install"] = json!({"hold_after_start": false});
    write_json(&path, &config);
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
    host.runtime.boot(&["node.a"]);
    root
}

// What is not a `config_replace` with a hold, or whose start was left running, is as before.
#[test]
fn start_rollback_515_t5_no_hold_a_start_left_running_and_an_update_are_as_before() {
    let temp = TempDir::new().expect("tempdir");

    // `up` after `down`: the installer's start, no hold of its own, whose start exits.
    {
        let host = FakeHost::new(&temp.path().join("up-work"));
        let root = adopted(temp.path(), "up", &host);
        let (down, exit) = gate_479_inst_h::rescue_line(&host, &root, "down", json!({}));
        assert_eq!(exit, 0, "{down}");
        let old = config_bytes(&root);
        exits(&host, 2);
        let (up, exit) = gate_479_inst_h::rescue_line(&host, &root, "up", json!({}));
        assert_eq!(exit, 1, "{up}");
        assert_eq!(
            top_value(&up, "install_refusal"),
            "runtime_start_failed",
            "{up}"
        );
        assert!(up.get("rollback").is_none(), "{up}");
        let (_, journal) = journals(&root).pop().expect("the start's journal");
        assert_eq!(journal["kind"], "start", "{journal}");
        assert!(journal["rollback"].is_null(), "{journal}");
        assert!(
            steps_of(&journal)
                .iter()
                .all(|step| step["kind"] != "reverse_files"),
            "{journal}"
        );
        assert_eq!(spawns(&host), 2);
        assert_eq!(config_bytes(&root), old);
    }

    // `config replace` whose new start is left running at its deadline (the stall rule's): no
    // return, the new file stays, the hold kept.
    {
        let host = FakeHost::new(&temp.path().join("hangs-work"));
        let root = adopted(temp.path(), "hangs", &host);
        let document: Value = serde_json::from_slice(&config_bytes(&root)).expect("JSON");
        let candidate = temp.path().join("hangs-candidate.json");
        let candidate_bytes = serde_json::to_vec(&document).expect("JSON");
        fs::write(&candidate, &candidate_bytes).expect("the candidate");
        host.runtime.starts.borrow_mut().push_back(FakeStart::Hangs);
        let (line, exit) = gate_479_inst_h::rescue_line(
            &host,
            &root,
            "config replace",
            json!({"file": word(&candidate)}),
        );
        assert_eq!(exit, 1, "{line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "runtime_start_failed",
            "{line}"
        );
        assert!(line.get("rollback").is_none(), "{line}");
        assert_eq!(line["hold"]["kept"], json!(true), "{line}");
        let (_, journal) = config_journal(&root);
        assert!(journal["rollback"].is_null(), "{journal}");
        assert_eq!(config_bytes(&root), candidate_bytes, "the new file stays");
        assert_eq!(spawns(&host), 1);
    }

    // A composite update whose new start exits: its build rolled back behind the rollback gate.
    {
        let host = FakeHost::new(&temp.path().join("update-work"));
        let root = deploy_root(temp.path(), "update", &host);
        exits(&host, 2);
        let planned = run(
            &host,
            &[
                "update",
                "plan",
                "--root",
                word(&root),
                "--build",
                C2,
                "--preview",
            ],
        );
        assert_eq!(code(&planned), "install_command_done", "{planned:?}");
        let plan_id = planned.members["plan_id"]
            .as_str()
            .unwrap_or_else(|| panic!("a plan id: {planned:?}"))
            .to_owned();
        let answer = run(
            &host,
            &[
                "update",
                "apply",
                "--root",
                word(&root),
                "--build",
                C2,
                "--plan",
                plan_id.as_str(),
                "--stop",
                "--hold",
                "deploy-515",
                "--start",
            ],
        );
        assert_eq!(code(&answer), "install_command_refused", "{answer:?}");
        assert_eq!(
            answer.outcome.value("install_refusal"),
            Some(&json!("deploy_rolled_back")),
            "{answer:?}"
        );
        assert_eq!(answer.members["rollback"]["to"], C1, "{answer:?}");
        assert!(
            answer.members["rollback"].get("candidate").is_none(),
            "{answer:?}"
        );
        let id = answer
            .outcome
            .value("install_operation_id")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("an operation id: {answer:?}"));
        let journal = journal_named(&root, id);
        assert_eq!(journal["kind"], "update", "{journal}");
        assert_eq!(journal["rollback"]["to"], C1, "{journal}");
        let reversal = steps_of(&journal)
            .into_iter()
            .find(|step| step["kind"] == "reverse_files")
            .unwrap_or_else(|| panic!("the reversal: {journal}"));
        assert_eq!(
            reversal["evidence"]["gate_passed"],
            json!(true),
            "the rollback gate judged: {reversal}"
        );
        assert_eq!(spawns(&host), 3);
        assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
    }
}

// Fix round 1: a binding taken away. `instance device neutral.b` to a handset first (done), then
// back to an emulator by the explicit form, which swaps the binding file, then the configuration;
// both starts of that new file exit. The return puts them back in the reverse order, the
// configuration first, then the binding file (so that a return stopped between the two leaves the
// handset entry with no row yet, the state the forward order passes through), starts the Runtime on
// the files of before and hands the hold back.
#[test]
fn start_rollback_515_t6_a_binding_taken_away_is_put_back_after_the_configuration() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_479_inst_h::running(temp.path(), "unbound", &host);
    let (there, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        gate_479_inst_h::to_handset(json!({})),
    );
    assert_eq!(exit, 0, "{there}");
    // A person resumes the instance the change paused (as `insth_l5` does), so the next change's
    // hold pauses both instances itself.
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == "neutral.b" {
            instance.pause = None;
        }
    }
    let handset = config_bytes(&root);
    let rows = binding_rows(&root);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let spawned = spawns(&host);
    exits(&host, 2);

    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": "neutral.b",
            "mumu_index": 1,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    );
    assert_eq!(exit, 1, "{line}");
    assert_rolled_back(&line);
    assert_eq!(line["rollback"]["config_restored"], json!(true), "{line}");
    assert_eq!(line["rollback"]["runtime_running"], json!(true), "{line}");
    assert_eq!(line["rollback"]["released"], json!(true), "{line}");

    // Both files are the handset's again: the configuration byte for byte, the binding file with
    // its row.
    assert_eq!(config_bytes(&root), handset);
    assert_eq!(binding_rows(&root), rows, "the binding file put back");

    // The journal: the binding file swapped first, then the configuration; put back in the reverse
    // order, the configuration first.
    let id = top_value(&line, "install_operation_id")
        .as_str()
        .unwrap_or_else(|| panic!("the operation: {line}"))
        .to_owned();
    let journal = journal_named(&root, &id);
    let bindings = swap_of(&journal, false);
    let configuration = swap_of(&journal, true);
    let number = |step: &Value| {
        step["n"]
            .as_u64()
            .unwrap_or_else(|| panic!("a step number: {step}"))
    };
    assert!(number(&bindings) < number(&configuration), "{journal}");
    let reversal = step_of(&journal, "reverse_files", true);
    assert_eq!(reversal["state"], "done", "{reversal}");
    assert_eq!(
        reversal["evidence"]["put_back"],
        json!([CONFIG, bindings["target"]]),
        "{reversal}"
    );
    assert_eq!(bindings["state"], "undone", "{journal}");
    assert_eq!(configuration["state"], "undone", "{journal}");

    // Two starts of the new file and one on the files of before.
    assert_eq!(
        spawns(&host),
        spawned + 3,
        "{:?}",
        host.runtime.calls.borrow()
    );
    assert!(host.runtime.running.get());
}

// Fix round 2: the return's close refused. `instance device neutral.b` to a handset whose new file
// does not start; once the new start is recorded and the return planned (step 7), every process
// probe fails, as the real one does when its query does not answer, so the close (no Runtime
// answering: `already_stopped`) cannot tell that no actingd runs under the root. The operation
// stays unfinished: both files the new ones, nothing started, the hold kept; the answer names the
// close and `op resume` alone. The probe back, `op resume` makes the return.
#[test]
fn start_rollback_515_t7_a_refused_close_of_the_return_stays_unfinished_and_starts_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_479_inst_h::running(temp.path(), "close-refused", &host);
    let old = config_bytes(&root);
    exits(&host, 2);
    let watched = root.clone();
    let fails = Rc::clone(&host.probe_fails);
    *host.on_step.borrow_mut() = Some(Box::new(move |n| {
        if n != 7 {
            return;
        }
        let (_, journal) = config_journal(&watched);
        if steps_of(&journal)[n - 1]["kind"] == "start" {
            fails.set(true);
        }
    }));

    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        gate_479_inst_h::to_handset(json!({})),
    );
    host.on_step.replace(None);
    host.probe_fails.set(false);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert!(
        has_refusal(&line["outcome"], "processes_unreadable"),
        "{line}"
    );
    let id = line["operation_id"]
        .as_str()
        .unwrap_or_else(|| panic!("the operation: {line}"))
        .to_owned();
    assert_eq!(line["rollback"]["config_restored"], json!(false), "{line}");
    assert_eq!(line["rollback"]["runtime_running"], json!(false), "{line}");
    assert_eq!(line["rollback"]["stopped_at"]["kind"], "close", "{line}");
    assert_eq!(line["hold"]["kept"], json!(true), "{line}");
    let reason = line["hold"]["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("the hold's reason: {line}"))
        .to_owned();
    assert_eq!(
        line["next"],
        json!({"resume": ["op", "resume", id]}),
        "{line}"
    );

    // Nothing started; both files are the new ones; the hold stays on its instances; the operation
    // stays unfinished, its return's close started and nothing put back.
    assert_eq!(spawns(&host), 2, "{:?}", host.runtime.calls.borrow());
    assert!(!host.runtime.running.get());
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(
            host.runtime.pause_of(alias).as_deref(),
            Some(reason.as_str()),
            "{alias}"
        );
    }
    assert!(root.join("install").join("current.json").is_file());
    assert_ne!(config_bytes(&root), old);
    assert_eq!(
        binding_rows(&root).len(),
        1,
        "the binding file still the new one"
    );
    let journal = journal_named(&root, &id);
    assert!(journal["finished_at_unix_ms"].is_null(), "{journal}");
    for configuration in [false, true] {
        assert_eq!(
            swap_of(&journal, configuration)["state"],
            "done",
            "{journal}"
        );
    }
    assert_eq!(
        step_of(&journal, "close", true)["state"],
        "started",
        "{journal}"
    );
    assert_eq!(
        step_of(&journal, "reverse_files", true)["state"],
        "planned",
        "{journal}"
    );

    // The cause gone, `op resume` closes, puts both files back, starts once on them and hands the
    // hold back: every step of the return ran.
    let (resumed, exit) =
        gate_479_inst_h::rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(exit, 1, "{resumed}");
    assert_rolled_back(&resumed);
    assert_eq!(
        resumed["rollback"]["config_restored"],
        json!(true),
        "{resumed}"
    );
    assert_eq!(resumed["rollback"]["released"], json!(true), "{resumed}");
    assert_eq!(config_bytes(&root), old);
    assert!(binding_rows(&root).is_empty(), "the binding file put back");
    assert_eq!(spawns(&host), 3);
    assert!(host.runtime.running.get());
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}");
    }
}

// Fix round 2: a rollback record whose return never ran. A crash between the write of the rollback
// record and the write of the return's steps leaves the record, the new start's step started and
// nothing planned after it; it is built here from a stop right after the second swap (step 6), the
// record and the started step written into the journal as that crash leaves them. `op resume`
// starts the new files again and they come ready: nothing returned, so the answer is the
// operation's own end, never `config_rolled_back`, and says nothing of a return.
#[test]
fn start_rollback_515_t8_a_rollback_record_without_its_return_is_not_a_return() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_479_inst_h::running(temp.path(), "recorded-only", &host);
    let old = config_bytes(&root);
    host.crash_after.set(Some(6));
    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        gate_479_inst_h::to_handset(json!({})),
    );
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    let (id, mut journal) = config_journal(&root);
    let start = step_of(&journal, "start", false);
    assert_eq!(start["n"], json!(7), "{journal}");
    assert_eq!(start["state"], "planned", "{journal}");
    for configuration in [false, true] {
        assert_eq!(
            swap_of(&journal, configuration)["state"],
            "done",
            "{journal}"
        );
    }
    assert!(journal["rollback"].is_null(), "{journal}");
    assert_eq!(spawns(&host), 0);

    // What the crash leaves: the record, the start step started, nothing planned after it.
    let to = journal["inputs"]["replaced_sha256"].clone();
    assert!(to.is_string(), "{journal}");
    journal["rollback"] = json!({
        "started_at_unix_ms": host.now_unix_ms(),
        "to": to,
        "failed": ["ready"],
        "reversed_at_unix_ms": null,
    });
    journal["steps"][6]["state"] = json!("started");
    write_json(
        &root
            .join("install")
            .join("operations")
            .join(format!("{id}.json")),
        &journal,
    );

    let (resumed, _) = gate_479_inst_h::rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert!(
        !has_refusal(&resumed["outcome"], "config_rolled_back"),
        "{resumed}"
    );
    assert!(resumed.get("rollback").is_none(), "{resumed}");

    // The new files run: one start, on the new configuration; nothing was put back.
    assert_eq!(spawns(&host), 1, "{:?}", host.runtime.calls.borrow());
    assert!(host.runtime.running.get());
    assert_ne!(config_bytes(&root), old);
    let journal = journal_named(&root, &id);
    assert!(journal["finished_at_unix_ms"].is_u64(), "{journal}");
    assert!(
        journal["rollback"]["reversed_at_unix_ms"].is_null(),
        "{journal}"
    );
    assert!(
        steps_of(&journal)
            .iter()
            .all(|step| step["kind"] != "reverse_files"),
        "{journal}"
    );
}
