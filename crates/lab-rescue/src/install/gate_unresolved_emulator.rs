// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (contracts/install-cli.md, "An instance the start left without an emulator";
// contracts/provider-startup.md, "An entry the discovery does not resolve"; the coordinator's
// rulings of 12-28): a start goes on without the emulator of an entry its discovery refuses for
// itself alone, and the Lab's check after a start says which instances that left out, by the refusal
// each start writes to its log.
// - `unresolved_emulator_t1_a_command_that_leaves_an_instance_without_one_fails_its_check`: `config
//   replace` of a file with a wrong index, and `instance add` with one, while the closed start had
//   resolved every entry: `post_check_failed`, the row `emulators` alone failed and `new` naming the
//   instance, the hold kept, the new file in place and the replaced one kept;
// - `unresolved_emulator_t2_one_left_so_before_is_named_and_fails_nothing`: an instance the closed
//   start had left out already, over a `config replace` that has nothing to do with it: done, the
//   hold handed back, the instance named in `emulators_unresolved` and in the caveat;
// - `unresolved_emulator_t3_an_entry_the_command_wrote_and_did_not_mend_fails`: the same instance,
//   over an `instance device` that writes its entry with another wrong index: `post_check_failed`,
//   `changed` naming it; over an `instance device` of the other instance: done, only named;
// - `unresolved_emulator_t4_without_the_closed_starts_log_nothing_is_judged`: the closed start's log
//   not there, and one that ends before its open's line: the row `not_evaluated` saying why, nothing
//   failed, the instance named;
// - `unresolved_emulator_t5_deploy_rollback_and_up_only_name_it`: an instance the closed start had
//   resolved: `deploy`, `rollback` and `up` are done, the row passes and names it, the answer too.
// The machine is the fake host of `fixture.rs` with its fake Runtime, fake watchdog and fake
// clock: no device, no emulator, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{BuildSpec, C1, C2, FakeHost, TAG, code, live_root, run, word, write_json};
use super::gate_479_inst_h::{rescue_line, running};
use super::host::Host;
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
/// The alias `instance add` adds.
const ADDED: &str = "neutral.added";
/// The code a start refuses an entry with whose index no emulator has.
const NO_MATCH: &str = "instance_discovery_no_match";
/// The caveat, and the member of an answer, that name the instances left out.
const UNRESOLVED: &str = "emulators_unresolved";

/// A start's refusal of the entry `alias`, whose index `index` no emulator has.
fn no_match(alias: &str, index: u16) -> Outcome {
    Outcome::relayed(NO_MATCH)
        .alias(alias)
        .instance_index(index)
}

/// Every start from here on refuses the entry `alias`, whose index is `index`.
fn leaves_out(host: &FakeHost, alias: &str, index: u16) {
    *host.runtime.unresolved_at_start.borrow_mut() = vec![no_match(alias, index)];
}

/// The configuration of `root` as bytes.
fn config_bytes(root: &Path) -> Vec<u8> {
    fs::read(root.join(CONFIG)).expect("the configuration")
}

/// A candidate beside `root`: its configuration written compactly (other bytes than the live
/// file's), with the index of `neutral.b` `index`.
fn candidate(base: &Path, root: &Path, index: u16) -> PathBuf {
    let mut document: Value = serde_json::from_slice(&config_bytes(root)).expect("JSON");
    document["instances"][1]["instance_index"] = json!(index);
    let path = base.join("candidate.json");
    fs::write(&path, serde_json::to_vec(&document).expect("JSON")).expect("the candidate");
    path
}

/// `instance device <alias>` to the emulator `index`.
fn to_index(alias: &str, index: u16) -> Value {
    json!({
        "alias": alias,
        "mumu_index": index,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
    })
}

/// The newest journal of `root` whose operation ran the checks after a start, and the row
/// `emulators` they recorded last.
fn checked(root: &Path) -> (Value, Value) {
    let mut found = fs::read_dir(root.join("install").join("operations"))
        .expect("the journals")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    found.sort();
    found
        .iter()
        .rev()
        .find_map(|path| {
            let journal: Value =
                serde_json::from_slice(&fs::read(path).expect("a journal")).expect("journal JSON");
            let row = journal["steps"]
                .as_array()?
                .iter()
                .rev()
                .find_map(|step| row_of(&step["evidence"]["checks"]))?;
            Some((journal, row))
        })
        .expect("a journal with the row emulators")
}

/// The row `emulators` of the rows `checks`; none when they hold none.
fn row_of(checks: &Value) -> Option<Value> {
    checks
        .as_array()?
        .iter()
        .find(|row| row["id"] == "emulators")
        .cloned()
}

/// The caveat [`UNRESOLVED`] in `outcome` or in one of its links, at any depth.
fn caveat_in(outcome: &Value) -> Option<&Value> {
    if outcome["values"]["install_caveat"] == UNRESOLVED {
        return Some(outcome);
    }
    outcome["causes"].as_array()?.iter().find_map(caveat_in)
}

/// `line` names `alias` alone as left without an emulator, in its member and in the caveat, and `row`
/// has its refusal.
fn assert_named(line: &Value, row: &Value, alias: &str) {
    assert_eq!(line[UNRESOLVED], json!([alias]), "{line}");
    let caveat = caveat_in(&line["outcome"]).unwrap_or_else(|| panic!("the caveat: {line}"));
    assert_eq!(caveat["values"]["count"], json!(1), "{caveat}");
    assert_eq!(caveat["values"]["names"], json!([alias]), "{caveat}");
    let unresolved = row["values"]["unresolved"]
        .as_array()
        .unwrap_or_else(|| panic!("the instances left out: {row}"));
    assert_eq!(unresolved.len(), 1, "{row}");
    assert_eq!(unresolved[0]["alias"], alias, "{row}");
    assert_eq!(unresolved[0]["outcome"]["code"], NO_MATCH, "{row}");
}

/// `line` is refused `post_check_failed` by the row `emulators` alone, its hold kept.
fn assert_check_failed(line: &Value, exit: u8, row: &Value) {
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        line["outcome"]["values"]["install_refusal"], "post_check_failed",
        "{line}"
    );
    assert_eq!(line["failed_checks"], json!(["emulators"]), "{line}");
    assert_eq!(line["hold"]["kept"], json!(true), "{line}");
    assert_eq!(row["result"], "fail", "{row}");
    assert_eq!(row["fail_class"], json!(true), "{row}");
}

/// `line` is the answer of a command that is done.
fn assert_done(line: &Value, exit: u8) {
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
}

// A wrong index a command wrote: the new start comes ready without that instance's emulator, which
// the start it closed had not left out.
#[test]
fn unresolved_emulator_t1_a_command_that_leaves_an_instance_without_one_fails_its_check() {
    {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let root = running(temp.path(), "replaced", &host);
        host.runtime
            .booted_with(&temp.path().join("booted.log"), &[]);
        leaves_out(&host, "neutral.b", 9);
        let old = config_bytes(&root);
        let file = candidate(temp.path(), &root, 9);

        let (line, exit) =
            rescue_line(&host, &root, "config replace", json!({"file": word(&file)}));
        let (journal, row) = checked(&root);
        assert_check_failed(&line, exit, &row);
        assert_named(&line, &row, "neutral.b");
        assert_eq!(row["values"]["new"], json!(["neutral.b"]), "{row}");
        assert_eq!(row["values"]["changed"], json!([]), "{row}");
        // As after any other check that fails: the new file stays, the replaced one is kept.
        assert_eq!(
            config_bytes(&root),
            fs::read(&file).expect("the candidate"),
            "{line}"
        );
        let kept = journal["inputs"]["backup"]
            .as_str()
            .unwrap_or_else(|| panic!("the kept file: {journal}"));
        assert_eq!(fs::read(kept).expect("the kept file"), old);
        assert!(host.runtime.running.get());
    }
    {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let root = running(temp.path(), "added", &host);
        host.runtime
            .booted_with(&temp.path().join("booted.log"), &[]);
        host.runtime
            .registers_at_start
            .borrow_mut()
            .push(ADDED.to_owned());
        leaves_out(&host, ADDED, 9);

        let mut params = to_index(ADDED, 9);
        params["game"] = json!("neutral-game");
        params["server"] = json!("neutral-server");
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        let (_, row) = checked(&root);
        assert_check_failed(&line, exit, &row);
        assert_named(&line, &row, ADDED);
        assert_eq!(row["values"]["new"], json!([ADDED]), "{row}");
    }
}

// An instance the closed start had left out already is no fault of a file that leaves its entry as it
// was.
#[test]
fn unresolved_emulator_t2_one_left_so_before_is_named_and_fails_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "before", &host);
    host.runtime
        .booted_with(&temp.path().join("booted.log"), &[no_match("neutral.b", 1)]);
    leaves_out(&host, "neutral.b", 1);
    let file = candidate(temp.path(), &root, 1);

    let (line, exit) = rescue_line(&host, &root, "config replace", json!({"file": word(&file)}));
    assert_done(&line, exit);
    let (_, row) = checked(&root);
    assert_named(&line, &row, "neutral.b");
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(row["values"]["new"], json!([]), "{row}");
    assert_eq!(row["values"]["changed"], json!([]), "{row}");
    assert_eq!(
        host.runtime.pause_of("neutral.a"),
        None,
        "the hold released"
    );
    assert_eq!(
        host.runtime.pause_of("neutral.b"),
        None,
        "the hold released"
    );
}

// The command that wrote the entry of such an instance and did not mend it has not done what it was
// asked; one that wrote another instance's entry has.
#[test]
fn unresolved_emulator_t3_an_entry_the_command_wrote_and_did_not_mend_fails() {
    for (alias, index) in [("neutral.b", 9), ("neutral.a", 5)] {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let root = running(temp.path(), "device", &host);
        host.runtime
            .booted_with(&temp.path().join("booted.log"), &[no_match("neutral.b", 1)]);
        leaves_out(&host, "neutral.b", if alias == "neutral.b" { 9 } else { 1 });

        let (line, exit) = rescue_line(&host, &root, "instance device", to_index(alias, index));
        let (journal, row) = checked(&root);
        assert_eq!(
            journal["inputs"]["instance_device"]["alias"], alias,
            "{journal}"
        );
        assert_named(&line, &row, "neutral.b");
        assert_eq!(row["values"]["new"], json!([]), "{alias}: {row}");
        if alias == "neutral.b" {
            assert_check_failed(&line, exit, &row);
            assert_eq!(row["values"]["changed"], json!(["neutral.b"]), "{row}");
        } else {
            assert_done(&line, exit);
            assert_eq!(row["result"], "pass", "{row}");
            assert_eq!(row["values"]["changed"], json!([]), "{row}");
        }
    }
}

// Without what the closed start said of its entries nothing tells an instance it had left out from
// one the command did: the row says so and fails nothing.
#[test]
fn unresolved_emulator_t4_without_the_closed_starts_log_nothing_is_judged() {
    for cut in [false, true] {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let root = running(temp.path(), "unread", &host);
        let log = temp.path().join("booted.log");
        host.runtime.booted_with(&log, &[]);
        if cut {
            fs::write(&log, b"").expect("cut the log before its open's line");
        } else {
            fs::rename(&log, log.with_extension("elsewhere")).expect("move the log away");
        }
        leaves_out(&host, "neutral.b", 9);
        let file = candidate(temp.path(), &root, 9);

        let (line, exit) =
            rescue_line(&host, &root, "config replace", json!({"file": word(&file)}));
        assert_done(&line, exit);
        let (_, row) = checked(&root);
        assert_named(&line, &row, "neutral.b");
        assert_eq!(row["result"], "not_evaluated", "cut {cut}: {row}");
        assert_eq!(
            row["values"]["why"], "closed_start_log_unread",
            "cut {cut}: {row}"
        );
        assert_eq!(
            row["values"]["closed_start_log"]["outcome"]["code"] == "foreign_os_error",
            !cut,
            "cut {cut}: {row}"
        );
    }
}

/// A root whose live build is C1, adopted, with the release folder of C2 beside it and a start of C1
/// logged after the adopt (the rollback gate's open of C1); its Runtime running `neutral.a`.
fn deploy_root(base: &Path, host: &FakeHost) -> (PathBuf, PathBuf) {
    let root = live_root(base, "deploy", &BuildSpec::new(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let release = base.join("deploy-release");
    let target = BuildSpec::new(C2);
    target.write_release(&release);
    write_json(&release.join("release-facts.json"), &target.facts(&release));
    let log = root.join(format!("actingd-{}.log", host.now_unix_ms()));
    host.runtime.booted_with(&log, &[]);
    host.runtime.boot(&["neutral.a"]);
    (root, release)
}

// A command that wrote no entry: an emulator that is gone is no fault of the build it starts, so
// nothing is rolled back for it, and the answer names it.
#[test]
fn unresolved_emulator_t5_deploy_rollback_and_up_only_name_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = deploy_root(temp.path(), &host);
    leaves_out(&host, "neutral.a", 0);

    let deploy = json!({"target": TAG, "dir": word(&release)});
    for (name, params) in [("deploy", deploy), ("rollback", json!({}))] {
        let (line, exit) = rescue_line(&host, &root, name, params);
        assert_done(&line, exit);
        let (_, row) = checked(&root);
        assert_named(&line, &row, "neutral.a");
        assert_eq!(row["result"], "pass", "{name}: {row}");
        assert!(row["values"].get("new").is_none(), "{name}: {row}");
    }

    let (down, exit) = rescue_line(&host, &root, "down", json!({}));
    assert_done(&down, exit);
    let (up, exit) = rescue_line(&host, &root, "up", json!({}));
    assert_done(&up, exit);
    let (journal, row) = checked(&root);
    assert_eq!(journal["kind"], "start", "{journal}");
    assert_named(&up, &row, "neutral.a");
    assert_eq!(row["result"], "pass", "{row}");
    assert!(row["values"].get("new").is_none(), "{row}");
}
