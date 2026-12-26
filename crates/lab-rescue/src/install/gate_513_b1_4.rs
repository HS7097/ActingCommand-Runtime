// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-4 (contracts/install-cli.md, "Replacing the configuration without a restart"): the
// rescue module's `config replace` on the fake roots and with the helpers of `gate_513_b1_3b`: a
// Runtime manifest that declares `runtime-client` [12, 21], a fake Runtime that runs `neutral.a` and
// `neutral.b` and answers `ApplyInstanceChange` as `FakeChange` says. The file the tests put in place
// changes the entry of `neutral.a`; that the running Runtime takes such a file, and refuses it while
// the instance is not quiet, is the Runtime's gate (`gate_513_b1_1b::edit`).
// - `b14_t1_a_change_is_applied_without_a_hold_or_a_restart`: the dry run and the apply alone are
//   asked; one journal (stage, swap, apply) with no hold;
// - `b14_t2_a_change_that_needs_quiet_holds_its_instance_alone`: that instance paused before the
//   apply and handed back after it, the other never touched, in the operation's own steps;
// - `b14_t3_a_file_that_is_no_such_change_restarts_and_names_its_keys`: refused by the dry run with
//   its keys, or answered as another kind of change, or no answer: the restart as before, one
//   operation, the dry run's part the swap's;
// - `b14_t4_an_apply_refused_not_quiet_puts_the_file_back_and_hands_its_pause_back`: no restart;
// - `b14_t5_an_apply_refused_unsupported_restarts_with_nothing_of_the_hold_left`;
// - `b14_t6_op_resume_applies_and_hands_the_pause_back`: after an apply with no answer: the old file
//   in use (held again first when the pause was lifted since) and the new one;
// - `b14_t7_undo_takes_the_file_back_only_while_the_runtime_does_not_run_on_it`.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep.

use super::fixture::{FakeChange, FakeHost, tree, word, write_json};
use super::gate_513_b1_3b::{
    APPLIES, ID_A, OTHER, PERSON, TARGET, config_of, file_hash, journal_of, journals, link_of,
    new_journals, request_words, rescue_line, running, step_kinds, step_named, step_names, step_of,
    top_code, top_value, unfinished,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// A member the Runtime takes in place, and one it takes only while the instance is quiet.
const IN_PLACE: &[&str] = &["idle"];
const QUIET: &[&str] = &["startup_package"];

/// The configuration of `root` with the entry of [`TARGET`] changed, written below `base` (outside
/// the root); its path and its document.
fn changed_file(base: &Path, root: &Path) -> (PathBuf, Value) {
    let mut config = config_of(root);
    config["instances"][0]["idle"] = json!({"action": "none"});
    let path = base.join("changed.json");
    write_json(&path, &config);
    (path, config)
}

fn replace(host: &FakeHost, root: &Path, file: &Path) -> (Value, u8) {
    rescue_line(host, root, "config replace", json!({"file": word(file)}))
}

/// The staged candidates left beside the live file.
fn parts(root: &Path) -> Vec<String> {
    tree(root)
        .into_keys()
        .filter(|name| !name.contains('/') && name.contains(".part"))
        .collect()
}

/// The reason of the one pause of [`TARGET`] the Runtime was asked, `lab-config-<ms>`.
fn hold_reason(host: &FakeHost) -> String {
    let words = request_words(host);
    let prefix = format!("pause {TARGET} ");
    let reason = words
        .iter()
        .find_map(|call| call.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("a pause of the target: {words:?}"));
    assert!(reason.starts_with("lab-config-"), "{reason}");
    reason.to_owned()
}

/// Whether the Runtime was stopped or started.
fn restarted(host: &FakeHost) -> bool {
    request_words(host)
        .iter()
        .any(|call| call == "shutdown" || call.starts_with("spawn"))
}

#[test]
fn b14_t1_a_change_is_applied_without_a_hold_or_a_restart() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "in-place", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let (file, changed) = changed_file(temp.path(), &root);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Changed(TARGET, IN_PLACE),
        FakeChange::Changed(TARGET, IN_PLACE),
    ]);

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_config_replace",
        "{line}"
    );
    assert_eq!(top_value(&line, "alias"), TARGET, "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{line}"
    );
    let dry_run = &step_named(&line, "dry_run")["result"];
    assert_eq!(dry_run["kind"], "change", "{line}");
    assert_eq!(dry_run["changed_members"], json!(IN_PLACE), "{line}");
    assert_eq!(line["changed"]["alias"], TARGET, "{line}");
    assert_eq!(line["changed"]["instance_id"], ID_A, "{line}");
    assert_eq!(line["changed"]["quiet"], json!(false), "{line}");
    assert!(line.get("hold").is_none(), "{line}");
    assert!(line.get("next").is_none(), "{line}");

    // The dry run and the apply alone; no instance paused, nothing restarted.
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert_eq!(host.runtime.pause_of(OTHER), None);
    assert!(host.runtime.global_pause.borrow().is_none());

    // The file in place, the replaced one kept, the dry run's part swapped in.
    assert_eq!(config_of(&root), changed);
    let backup = line["backup"].as_str().expect("the kept file's path");
    assert_eq!(fs::read(backup).expect("the kept file"), old);
    assert_eq!(parts(&root), Vec::<String>::new());

    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert_eq!(journal["kind"], "config_replace", "{journal}");
    assert_eq!(journal["inputs"]["hold"], Value::Null, "{journal}");
    assert_eq!(
        journal["inputs"]["instance_change"]["changed_members"],
        json!(IN_PLACE),
        "{journal}"
    );
    assert_eq!(
        step_kinds(journal),
        [
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done"),
        ],
        "{journal}"
    );
    let applied = step_of(journal, "apply_change");
    assert_eq!(applied["intent"]["change"], json!(true), "{applied}");
    assert!(applied["intent"].get("quiet").is_none(), "{applied}");
    assert_eq!(
        applied["evidence"]["verified"]["failed"],
        json!([]),
        "{applied}"
    );
    assert_eq!(
        applied["evidence"]["verified"]["selection"],
        file_hash(&root).as_str(),
        "{applied}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b14_t2_a_change_that_needs_quiet_holds_its_instance_alone() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "quiet", &host, APPLIES);
    let (file, changed) = changed_file(temp.path(), &root);
    let before = journals(&root);
    // Another party's pause of the other instance, which stays.
    host.runtime.pause_as(OTHER, PERSON);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Changed(TARGET, QUIET),
        FakeChange::Changed(TARGET, QUIET),
    ]);

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause", "apply"],
        "{line}"
    );
    let reason = hold_reason(&host);
    assert_eq!(
        request_words(&host),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {reason}"),
            "apply".to_owned(),
            format!("resume {TARGET}"),
        ]
    );
    assert_eq!(line["changed"]["quiet"], json!(true), "{line}");
    assert_eq!(line["changed"]["pause_reason"], reason.as_str(), "{line}");
    assert_eq!(line["hold"]["kept"], json!(false), "{line}");
    assert_eq!(
        line["hold"]["release"]["resumed"],
        json!([TARGET]),
        "{line}"
    );
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(PERSON));
    assert_eq!(config_of(&root), changed);

    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert_eq!(
        step_kinds(journal),
        [
            ("pause", "done"),
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done"),
            ("release_hold", "done"),
        ],
        "{journal}"
    );
    assert_eq!(
        step_of(journal, "pause")["intent"]["instances"],
        json!([TARGET]),
        "{journal}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b14_t3_a_file_that_is_no_such_change_restarts_and_names_its_keys() {
    let temp = TempDir::new().expect("tempdir");
    let named: &[&str] = &["external_runners", "instances[neutral.a].idle"];
    for (case, answer, code, keys) in [
        (
            "two-changes",
            FakeChange::RefusedNaming("not_single_instance", named),
            "instance_change_refused",
            json!(named),
        ),
        (
            "restart-member",
            FakeChange::RefusedNaming(
                "unsupported_change",
                &["instances[neutral.a].instance_index"],
            ),
            "instance_change_refused",
            json!(["instances[neutral.a].instance_index"]),
        ),
        (
            "unanswered",
            FakeChange::Unsupported,
            "runtime_operation_unsupported",
            Value::Null,
        ),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        host.runtime.changes.borrow_mut().push_back(answer);

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{case}: {line}");
        assert_eq!(
            step_names(&line),
            ["check_config", "dry_run", "swap", "alive", "release"],
            "{case}: {line}"
        );
        let dry_run = step_named(&line, "dry_run");
        assert_eq!(dry_run["outcome"]["code"], code, "{case}: {line}");
        assert_eq!(dry_run["result"]["restart_keys"], keys, "{case}: {line}");
        assert!(restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(
            !request_words(&host).iter().any(|call| call == "apply"),
            "{case}: nothing is applied"
        );
        assert_eq!(config_of(&root), changed, "{case}");
        assert_eq!(parts(&root), Vec::<String>::new(), "{case}");
        let written = new_journals(&root, &before);
        let swaps = written
            .iter()
            .filter(|(_, journal)| journal["kind"] == "config_replace")
            .collect::<Vec<_>>();
        assert_eq!(swaps.len(), 1, "{case}: {written:?}");
        assert!(
            swaps[0].1["inputs"].get("instance_change").is_none(),
            "{case}: {}",
            swaps[0].1
        );
        assert!(!unfinished(&root), "{case}");
    }
}

#[test]
fn b14_t4_an_apply_refused_not_quiet_puts_the_file_back_and_hands_its_pause_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "not-quiet", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let (file, _) = changed_file(temp.path(), &root);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Changed(TARGET, QUIET),
        FakeChange::Refused("instance_not_quiet"),
    ]);

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "instance_not_quiet",
        "{line}"
    );
    assert_eq!(line["hold"]["kept"], json!(false), "{line}");
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(!restarted(&host), "{:?}", request_words(&host));
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_kinds(&written[0].1),
        [
            ("pause", "done"),
            ("stage_file", "done"),
            ("swap_file", "undone"),
            ("apply_change", "done"),
            ("release_hold", "planned"),
        ],
        "{written:?}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b14_t5_an_apply_refused_unsupported_restarts_with_nothing_of_the_hold_left() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "fallback", &host, APPLIES);
    let (file, changed) = changed_file(temp.path(), &root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Changed(TARGET, QUIET),
        FakeChange::Refused("unsupported_change"),
    ]);

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        [
            "check_config",
            "dry_run",
            "pause",
            "apply",
            "swap",
            "alive",
            "release"
        ],
        "{line}"
    );
    assert!(restarted(&host), "{:?}", request_words(&host));
    // The hot path's own pause was handed back before the restart's hold.
    let words = request_words(&host);
    let resumed = words
        .iter()
        .position(|call| *call == format!("resume {TARGET}"))
        .expect("the pause handed back");
    let shutdown = words
        .iter()
        .position(|call| call == "shutdown")
        .expect("the restart's close");
    assert!(resumed < shutdown, "{words:?}");
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert_eq!(host.runtime.pause_of(OTHER), None);
    assert_eq!(config_of(&root), changed);
    assert!(!unfinished(&root));
}

#[test]
fn b14_t6_op_resume_applies_and_hands_the_pause_back() {
    let temp = TempDir::new().expect("tempdir");
    // The old file in use with the pause still held, the pause lifted since (held again first), and
    // the new file in use already (nothing applied again).
    for (case, lifted, in_use) in [
        ("held", false, false),
        ("lifted", true, false),
        ("in-use", false, true),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, QUIET),
            FakeChange::Lost { applied: false },
            FakeChange::Changed(TARGET, QUIET),
        ]);
        let (line, exit) = replace(&host, &root, &file);
        assert_ne!(exit, 0, "{case}: {line}");
        assert_eq!(
            top_code(&line),
            "install_operation_interrupted",
            "{case}: {line}"
        );
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{case}: {written:?}");
        let id = written[0].0.clone();
        assert_eq!(
            line["next"]["resume"],
            json!(["op", "resume", id]),
            "{case}: {line}"
        );
        let reason = hold_reason(&host);
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            Some(reason.as_str()),
            "{case}: still held"
        );
        assert_eq!(config_of(&root), changed, "{case}: the file stays");
        if lifted {
            for instance in host.runtime.instances.borrow_mut().iter_mut() {
                if instance.alias == TARGET {
                    instance.pause = None;
                }
            }
        }
        if in_use {
            *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
        }

        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        assert_eq!(exit, 0, "{case}: {resumed}");
        assert!(!unfinished(&root), "{case}");
        let pause = format!("pause {TARGET} {reason}");
        let mut expected = vec!["dry run".to_owned(), pause.clone(), "apply".to_owned()];
        if lifted {
            expected.push(pause);
        }
        if !in_use {
            expected.push("apply".to_owned());
        }
        expected.push(format!("resume {TARGET}"));
        assert_eq!(request_words(&host), expected, "{case}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
        let journal = journal_of(&root, &id);
        assert_eq!(
            step_of(&journal, "apply_change")["evidence"]["verified"]["failed"],
            json!([]),
            "{case}: {journal}"
        );
        assert_eq!(
            step_of(&journal, "release_hold")["state"],
            "done",
            "{case}: {journal}"
        );
    }
}

#[test]
fn b14_t7_undo_takes_the_file_back_only_while_the_runtime_does_not_run_on_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "undo", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let (file, changed) = changed_file(temp.path(), &root);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Changed(TARGET, IN_PLACE),
        FakeChange::Changed(TARGET, IN_PLACE),
    ]);
    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    let id = new_journals(&root, &before)[0].0.clone();
    let backup = line["backup"].as_str().expect("the kept file").to_owned();

    // Applied, the Runtime running: refused, nothing moved, the way back the kept file.
    let halfway = tree(&root);
    let (refused, exit) = rescue_line(&host, &root, "undo", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "change_applied",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "alias"), TARGET, "{refused}");
    assert_eq!(
        refused["next"]["config_restore"],
        json!(["config", "restore", backup]),
        "{refused}"
    );
    assert_eq!(tree(&root), halfway);
    assert_eq!(config_of(&root), changed);

    // No Runtime running: the old file back, which its next start reads.
    host.runtime.running.set(false);
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert!(undone.get("hold").is_none(), "{undone}");
    assert!(!unfinished(&root));
}
