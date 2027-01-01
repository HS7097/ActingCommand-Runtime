// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-4 (contracts/install-cli.md, "Replacing the configuration without a restart"): the
// rescue module's `config replace` on the fake roots and with the helpers of `gate_513_b1_3b`: a
// Runtime manifest that declares `runtime-client` [12, 21], a fake Runtime that runs `neutral.a` and
// `neutral.b` and answers `ApplyInstanceChange` as `FakeChange` says. The file the tests put in place
// changes the entry of `neutral.a`; that the running Runtime takes such a file, and refuses it while
// the instance is not quiet, is the Runtime's gate (`gate_513_b1_1b::edit`).
// - `b14_t1_a_change_is_applied_without_a_hold_or_a_restart`: the dry run and the apply alone are
//   asked; one journal (stage, swap, apply) with no hold; the run-time instructions as they were;
// - `b14_t2_a_change_that_needs_quiet_holds_its_instance_alone`: that instance paused before the
//   apply and handed back after it, the other never touched, in the operation's own steps;
// - `b14_t3_a_file_that_is_no_such_change_restarts_and_names_its_keys`: refused by the dry run with
//   its keys, not known to it, or (fix round 1) answered as another kind of change (the external
//   runners alone, one instance added, one removed): the restart as before, nothing applied, one
//   operation, the dry run's part the swap's;
// - `b14_t4_an_apply_refused_not_quiet_puts_the_file_back_and_hands_its_pause_back`: no restart;
// - `b14_t5_an_apply_refused_unsupported_restarts_with_nothing_of_the_hold_left`;
// - `b14_t6_op_resume_applies_and_hands_the_pause_back`: after an apply with no answer: the old file
//   in use (held again first when the pause was lifted since) and the new one;
// - `b14_t7_undo_takes_the_file_back_only_while_the_runtime_does_not_run_on_it`.
// Fix round 1:
// - `b14_t8_a_hold_with_a_deadline_refuses_the_change_and_names_the_way_on`: a takeover's, and
//   another tool's: nothing held, swapped or restarted;
// - `b14_t9_a_change_a_realtime_takeover_refuses_names_its_hand_back`: the file put back;
// - `b14_t10_an_instruction_the_file_drops_fails_the_checks_and_is_named`: in place and with the
//   instance held, whose hold stays; and found by `op resume`;
// - `b14_t11_config_restore_takes_the_same_path`;
// - `b14_t12_a_live_file_another_hand_changed_refuses_before_anything_is_swapped`.
// Fix round 2:
// - `b14_t13_instructions_others_set_meanwhile_are_no_fault_of_the_file`: of another instance and of
//   none, set, cleared or changed while the file is applied, and before `op resume` reads them: the
//   checks pass and the operation's own hold is handed back.
// Hot slice 4:
// - `hot4_t1_backends_that_do_not_open_end_the_change_refused_with_the_way_back`: the file in place, the
//   hold handed back, `next` the `config restore` that ends it;
// - `hot4_t2_a_change_of_backends_says_whether_they_opened`: opened, or not known yet and how to change
//   them back; a change of no backend says nothing of them.
// Hot slice 4 fix round 1:
// - `hot4_t3_only_the_listed_reasons_say_nothing_of_the_backends`: every other failure, one with no code
//   too, is backends that did not open;
// - `hot4_t4_the_release_hold_of_a_change_that_kept_its_hold_says_whether_its_backends_opened`: with a
//   dropped backend instruction, whose way back is a command of its own;
// - `hot4_t5_a_change_refused_for_a_fence_names_the_way_out_in_order`.
// An emulator renumbered (since 0.12.200):
// - `renumber_l1_the_pause_is_handed_back_only_when_both_emulators_have_one_name`: another name, and a
//   Runtime that does not say, keep it for a person, the answer naming both emulators and the ways on;
// - `renumber_l2_a_refused_number_puts_the_file_back_and_hands_the_pause_back`: no restart;
// - `renumber_l3_op_resume_keeps_the_pause_unless_the_runtime_said_one_name`;
// - `renumber_l4_another_partys_pause_is_never_said_to_be_the_operations`;
// - `renumber_l5_with_no_runtime_op_resume_says_to_look_and_the_pause_stays`: none running still, or one
//   started since by another hand.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep.

use super::files;
use super::fixture::{FakeChange, FakeHost, OnceHook, tree, word, write_json};
use super::gate_513_b1_3b::{
    APPLIES, ID_A, ID_B, OTHER, PERSON, TARGET, config_of, file_hash, journal_of, journals,
    link_of, new_journals, request_words, rescue_line, running, step_kinds, step_named, step_names,
    step_of, top_code, top_value, unfinished,
};
use actingcommand_contract::{
    InstanceChangeKind, InstanceDeviceChange, InstanceDeviceKind, InstanceDeviceView,
    SchedulingResumeCaptureCheck, SchedulingResumeSelfCheck, SchedulingResumeTouchCheck,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// A member the Runtime takes in place, and one it takes only while the instance is quiet.
const IN_PLACE: &[&str] = &["idle"];
const QUIET: &[&str] = &["startup_package"];
/// Hot slice 4: both backends, as the Runtime names a change of them.
const BACKENDS: &[&str] = &["capture_backend", "touch_backend"];
/// A takeover's hold, which is the takeover's id, and its deadline.
const TAKEOVER: &str = "lab-takeover-1700000060000";
const TAKEOVER_ENDS: u64 = 1_700_000_060_000;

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

/// The instruction on the member the changed file names, and another one.
fn instructions() -> Vec<(String, String)> {
    vec![
        (changed_key(), "\"stop_emulator\"".to_owned()),
        ("schedule.anything".to_owned(), "1".to_owned()),
    ]
}

/// The configuration key of the member the changed file names.
fn changed_key() -> String {
    format!("instance.{ID_A}.idle.action")
}

/// Those of [`instructions`] on the changed instance's keys, as the checks compare them (fix round 2).
fn compared_instructions() -> Value {
    json!([{"config_key": changed_key(), "value_json": "\"stop_emulator\""}])
}

/// `config replace` of `file`, as `next` names it.
fn again(file: &Path) -> Value {
    let resolved = fs::canonicalize(file).expect("the file's path");
    json!(["config", "replace", files::plain(&resolved)])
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
    *host.runtime.instructions.borrow_mut() = instructions();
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
    let compared = &applied["evidence"]["verified"]["instructions"];
    assert_eq!(compared["dropped"], json!([]), "{applied}");
    assert_eq!(compared["expected"], compared_instructions(), "{applied}");
    assert_eq!(compared["actual"], compared["expected"], "{applied}");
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
            FakeChange::RefusedNaming("unsupported_change", &["instances[neutral.a].device_group"]),
            "instance_change_refused",
            json!(["instances[neutral.a].device_group"]),
        ),
        (
            "unanswered",
            FakeChange::Unsupported,
            "runtime_operation_unsupported",
            Value::Null,
        ),
        (
            "external-runners",
            FakeChange::Answered(InstanceChangeKind::ExternalRunners),
            "install_command_done",
            Value::Null,
        ),
        (
            "added",
            FakeChange::Answered(InstanceChangeKind::Add),
            "install_command_done",
            Value::Null,
        ),
        (
            "removed",
            FakeChange::Answered(InstanceChangeKind::Remove),
            "install_command_done",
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
        if let FakeChange::Answered(kind) = answer {
            assert_eq!(dry_run["result"]["kind"], json!(kind), "{case}: {line}");
        }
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

#[test]
fn b14_t8_a_hold_with_a_deadline_refuses_the_change_and_names_the_way_on() {
    let temp = TempDir::new().expect("tempdir");
    for (case, hold) in [("takeover", TAKEOVER), ("other-tool", "agent.hold")] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, _) = changed_file(temp.path(), &root);
        let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
        let before = journals(&root);
        host.runtime.pause_until(TARGET, hold, TAKEOVER_ENDS);
        host.runtime
            .changes
            .borrow_mut()
            .push_back(FakeChange::Changed(TARGET, QUIET));

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "runtime_stop_failed",
            "{case}: {line}"
        );
        // Whose hold it is, on which instance, until when.
        let held = link_of(&line["outcome"], "scheduling_pause_held_until_deadline")
            .unwrap_or_else(|| panic!("{case}: the hold: {line}"));
        assert_eq!(held["values"]["alias"], TARGET, "{case}: {line}");
        assert_eq!(held["values"]["pause_reason"], hold, "{case}: {line}");
        assert_eq!(
            held["values"]["due_at_unix_ms"],
            json!(TAKEOVER_ENDS),
            "{case}: {line}"
        );
        assert_eq!(
            step_names(&line),
            ["check_config", "dry_run"],
            "{case}: {line}"
        );
        // The way on: a takeover's hand-back, then the command again.
        let hand_back = if hold == TAKEOVER {
            json!(["handback", TARGET, "--takeover", TAKEOVER])
        } else {
            Value::Null
        };
        assert_eq!(line["next"]["handback"], hand_back, "{case}: {line}");
        assert_eq!(
            line["next"]["config_replace"],
            again(&file),
            "{case}: {line}"
        );

        // Nothing held, swapped, applied or restarted; the hold as it was.
        assert_eq!(request_words(&host), ["dry run"], "{case}");
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            Some(hold),
            "{case}"
        );
        assert_eq!(
            host.runtime.deadline_of(TARGET),
            Some(TAKEOVER_ENDS),
            "{case}"
        );
        assert_eq!(
            fs::read(root.join("actingd.config.json")).expect("the configuration"),
            old,
            "{case}"
        );
        assert!(new_journals(&root, &before).is_empty(), "{case}");
        assert!(!unfinished(&root), "{case}");
    }
}

#[test]
fn b14_t9_a_change_a_realtime_takeover_refuses_names_its_hand_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "realtime", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let (file, _) = changed_file(temp.path(), &root);
    host.runtime.pause_until(TARGET, TAKEOVER, TAKEOVER_ENDS);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Changed(TARGET, IN_PLACE),
        FakeChange::HeldBy(TARGET, TAKEOVER),
    ]);

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(refused["values"]["hold_reason"], TAKEOVER, "{line}");
    assert_eq!(
        line["next"]["handback"],
        json!(["handback", TARGET, "--takeover", TAKEOVER]),
        "{line}"
    );
    assert_eq!(line["next"]["config_replace"], again(&file), "{line}");
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(TAKEOVER));
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert!(!unfinished(&root));
}

#[test]
fn b14_t10_an_instruction_the_file_drops_fails_the_checks_and_is_named() {
    let temp = TempDir::new().expect("tempdir");
    // Applied in place; with the instance held first; and by an apply with no answer, whose effect
    // `op resume` finds.
    for (case, members, lost) in [
        ("in-place", IN_PLACE, false),
        ("held", QUIET, false),
        ("resumed", IN_PLACE, true),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        *host.runtime.instructions.borrow_mut() = instructions();
        host.runtime.drops_at_apply.borrow_mut().push(changed_key());
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, members),
            if lost {
                FakeChange::Lost { applied: false }
            } else {
                FakeChange::Changed(TARGET, members)
            },
        ]);

        let (mut line, mut exit) = replace(&host, &root, &file);
        let id = new_journals(&root, &before)[0].0.clone();
        if lost {
            assert_eq!(
                top_code(&line),
                "install_operation_interrupted",
                "{case}: {line}"
            );
            // The apply took effect after all: the file in use, the instruction gone.
            *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
            host.runtime
                .instructions
                .borrow_mut()
                .retain(|(key, _)| *key != changed_key());
            (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        }
        assert_ne!(exit, 0, "{case}: {line}");
        assert!(
            line.to_string()
                .contains("\"install_refusal\":\"post_check_failed\""),
            "{case}: {line}"
        );
        assert_eq!(
            line["failed_checks"],
            json!(["instructions"]),
            "{case}: {line}"
        );
        assert_eq!(
            line["instructions"]["dropped"],
            json!([changed_key()]),
            "{case}: {line}"
        );
        assert_eq!(
            line["instructions"]["expected"],
            compared_instructions(),
            "{case}: {line}"
        );
        // The file the Runtime took stays, nothing restarted; the operation has ended.
        assert_eq!(config_of(&root), changed, "{case}");
        assert!(!restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(!unfinished(&root), "{case}");
        let journal = journal_of(&root, &id);
        assert_eq!(
            step_of(&journal, "apply_change")["evidence"]["verified"]["failed"],
            json!(["instructions"]),
            "{case}: {journal}"
        );
        if members == QUIET {
            // The operation's own hold stays, and the answer says how to release it.
            let reason = hold_reason(&host);
            assert_eq!(
                host.runtime.pause_of(TARGET).as_deref(),
                Some(reason.as_str()),
                "{case}"
            );
            assert_eq!(line["hold"]["kept"], json!(true), "{case}: {line}");
            assert_eq!(
                line["next"]["release_hold"],
                json!(["release-hold", reason]),
                "{case}: {line}"
            );
        } else {
            assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
            assert!(line.get("hold").is_none(), "{case}: {line}");
        }
    }
}

#[test]
fn b14_t11_config_restore_takes_the_same_path() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "restore", &host, APPLIES);
    let old = config_of(&root);
    let (file, changed) = changed_file(temp.path(), &root);
    host.runtime
        .changes
        .borrow_mut()
        .extend([FakeChange::Changed(TARGET, IN_PLACE); 4]);
    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(config_of(&root), changed);
    let backup = line["backup"].as_str().expect("the kept file").to_owned();
    let before = journals(&root);

    let (restored, exit) = rescue_line(&host, &root, "config restore", json!({"backup": backup}));
    assert_eq!(exit, 0, "{restored}");
    assert_eq!(
        top_value(&restored, "operation"),
        "install_config_restore",
        "{restored}"
    );
    assert_eq!(
        step_names(&restored),
        ["check_config", "dry_run", "apply"],
        "{restored}"
    );
    assert_eq!(
        request_words(&host),
        ["dry run", "apply", "dry run", "apply"]
    );
    assert!(!restarted(&host), "{:?}", request_words(&host));
    assert_eq!(config_of(&root), old);
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_kinds(&written[0].1),
        [
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done"),
        ],
        "{written:?}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b14_t12_a_live_file_another_hand_changed_refuses_before_anything_is_swapped() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "moved", &host, APPLIES);
    let (file, _) = changed_file(temp.path(), &root);
    let before = journals(&root);
    // Another hand's change once the command read the live file.
    let config = root.join("actingd.config.json");
    let mut theirs = fs::read(&config).expect("the configuration");
    theirs.push(b'\n');
    let hook: OnceHook = {
        let (config, theirs) = (config.clone(), theirs.clone());
        Box::new(move || fs::write(&config, &theirs).expect("another hand's change"))
    };
    *host.programs.on_check_config.borrow_mut() = Some(hook);
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Changed(TARGET, QUIET));

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_base_changed",
        "{line}"
    );
    assert_eq!(request_words(&host), ["dry run"], "nothing held or applied");
    assert_eq!(fs::read(&config).expect("the configuration"), theirs);
    assert!(new_journals(&root, &before).is_empty());
    assert!(!unfinished(&root));
}

#[test]
fn b14_t13_instructions_others_set_meanwhile_are_no_fault_of_the_file() {
    let temp = TempDir::new().expect("tempdir");
    let others = |member: &str| format!("instance.{ID_B}.{member}");
    let own = instructions().remove(0);
    // Meanwhile one of the other instance's instructions is cleared and another one of it set, and
    // the one of no instance is set to another value; the changed instance's stays.
    let cleared = (others("idle.action"), "\"none\"".to_owned());
    let set = [
        (others("start_emulator"), "true".to_owned()),
        ("schedule.anything".to_owned(), "2".to_owned()),
    ];
    let after = std::iter::once(own)
        .chain(set.iter().cloned())
        .collect::<Vec<_>>();
    // Applied in place; with the instance held first; and by an apply with no answer, whose effect
    // `op resume` finds.
    for (case, members, lost) in [
        ("in-place", IN_PLACE, false),
        ("held", QUIET, false),
        ("resumed", QUIET, true),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        let mut recorded = instructions();
        recorded.push(cleared.clone());
        recorded.sort();
        *host.runtime.instructions.borrow_mut() = recorded;
        host.runtime
            .drops_at_apply
            .borrow_mut()
            .extend([cleared.0.clone(), set[1].0.clone()]);
        host.runtime
            .sets_at_apply
            .borrow_mut()
            .extend(set.iter().cloned());
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, members),
            if lost {
                FakeChange::Lost { applied: false }
            } else {
                FakeChange::Changed(TARGET, members)
            },
        ]);

        let (mut line, mut exit) = replace(&host, &root, &file);
        let id = new_journals(&root, &before)[0].0.clone();
        if lost {
            assert_eq!(
                top_code(&line),
                "install_operation_interrupted",
                "{case}: {line}"
            );
            // The apply took effect after all: the file in use, and the others' instructions since.
            *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
            *host.runtime.instructions.borrow_mut() = after.clone();
            (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        }
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(*host.runtime.instructions.borrow(), after, "{case}");
        let journal = journal_of(&root, &id);
        let verified = &step_of(&journal, "apply_change")["evidence"]["verified"];
        assert_eq!(verified["failed"], json!([]), "{case}: {journal}");
        assert_eq!(
            verified["instructions"],
            json!({
                "expected": compared_instructions(),
                "actual": compared_instructions(),
                "dropped": [],
            }),
            "{case}: {journal}"
        );
        // Nothing is held or unfinished afterwards, and nothing restarted.
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
        assert_eq!(config_of(&root), changed, "{case}");
        assert!(!restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(!unfinished(&root), "{case}");
    }
}

/// The self-check a resume's reconnect answers: passed, or failed as `failure`.
pub(super) fn reconnect(failure: Option<&str>) -> SchedulingResumeSelfCheck {
    let ok = failure.is_none();
    SchedulingResumeSelfCheck {
        capture: SchedulingResumeCaptureCheck {
            ok,
            width: ok.then_some(1280),
            height: ok.then_some(720),
            capture_backend: ok.then(|| "neutral-capture".to_owned()),
        },
        touch: SchedulingResumeTouchCheck {
            ok,
            backend: ok.then(|| "neutral-touch".to_owned()),
            max_x: ok.then_some(1280),
            max_y: ok.then_some(720),
            invasive: false,
        },
        failure_code: failure.map(str::to_owned),
    }
}

/// The next dry run and apply of a file that changes `members` of [`TARGET`], whose resume then answers
/// `check`.
fn answers(
    host: &FakeHost,
    members: &'static [&'static str],
    check: Option<SchedulingResumeSelfCheck>,
) {
    host.runtime
        .changes
        .borrow_mut()
        .extend([FakeChange::Changed(TARGET, members); 2]);
    if let Some(check) = check {
        host.runtime
            .selfchecks_at_release
            .borrow_mut()
            .insert(TARGET.to_owned(), check);
    }
}

// Goes red when a change whose new backends the resume could not open answers done.
#[test]
fn hot4_t1_backends_that_do_not_open_end_the_change_refused_with_the_way_back() {
    let temp = TempDir::new().expect("tempdir");
    for (case, failure) in [
        ("touch", "input_backend_open_failed"),
        ("capture", "capture_check_failed"),
        ("first-frame", "capture_backend_operation_failed"),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let old = config_of(&root);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        answers(&host, BACKENDS, Some(reconnect(Some(failure))));

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "post_check_failed",
            "{case}: {line}"
        );
        assert!(
            link_of(&line["outcome"], failure).is_some(),
            "{case}: {line}"
        );
        assert_eq!(
            line["failed_checks"],
            json!(["selfcheck"]),
            "{case}: {line}"
        );
        assert_eq!(line["backends"]["alias"], TARGET, "{case}: {line}");
        assert_eq!(
            line["backends"]["members"],
            json!(["touch_backend", "capture_backend"]),
            "{case}: {line}"
        );
        assert_eq!(line["backends"]["opened"], json!(false), "{case}: {line}");
        assert_eq!(line["backends"]["cause"], failure, "{case}: {line}");

        // The file is in place and the operation has ended, its hold handed back; nothing restarted.
        assert_eq!(config_of(&root), changed, "{case}");
        assert_eq!(line["hold"]["kept"], json!(false), "{case}: {line}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
        assert!(!restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(!unfinished(&root), "{case}");
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{case}: {written:?}");
        let journal = &written[0].1;
        let released = step_of(journal, "release_hold");
        assert_eq!(released["state"], "done", "{case}: {journal}");
        assert_eq!(
            released["evidence"]["backends"], line["backends"],
            "{case}: {journal}"
        );

        // The way back it names, taken: the same way, and the old backends open.
        let backup = &journal["inputs"]["backup"];
        assert_eq!(
            line["next"],
            json!({"config_restore": ["config", "restore", backup]}),
            "{case}: {line}"
        );
        answers(&host, BACKENDS, Some(reconnect(None)));
        let (restored, exit) =
            rescue_line(&host, &root, "config restore", json!({"backup": backup}));
        assert_eq!(exit, 0, "{case}: {restored}");
        assert_eq!(
            restored["backends"]["opened"],
            json!(true),
            "{case}: {restored}"
        );
        assert_eq!(config_of(&root), old, "{case}");
        assert!(!restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(!unfinished(&root), "{case}");
    }
}

// Goes red when a change of backends whose instance could not be prepared yet does not say so, or
// names its way back as a step left to do.
#[test]
fn hot4_t2_a_change_of_backends_says_whether_they_opened() {
    let temp = TempDir::new().expect("tempdir");
    for (case, check, theirs, opened) in [
        ("opened", Some(reconnect(None)), false, json!(true)),
        (
            "emulator-stopped",
            Some(reconnect(Some("instance_not_running"))),
            false,
            Value::Null,
        ),
        ("their-pause", None, true, Value::Null),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        if theirs {
            host.runtime.pause_as(TARGET, PERSON);
        }
        let cause = check.as_ref().and_then(|check| check.failure_code.clone());
        answers(&host, BACKENDS, check);

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{case}: {line}");
        assert_eq!(config_of(&root), changed, "{case}");
        assert!(line.get("next").is_none(), "{case}: {line}");
        let said = &line["backends"];
        assert_eq!(said["alias"], TARGET, "{case}: {line}");
        assert_eq!(said["opened"], opened, "{case}: {line}");
        assert_eq!(said["cause"], json!(cause), "{case}: {line}");
        let written = new_journals(&root, &before);
        let backup = &written[0].1["inputs"]["backup"];
        if opened.is_null() {
            assert!(said["note"].is_string(), "{case}: {line}");
            assert_eq!(
                said["change_back"],
                json!(["config", "restore", backup]),
                "{case}: {line}"
            );
        } else {
            assert!(said.get("note").is_none(), "{case}: {line}");
            assert!(said.get("change_back").is_none(), "{case}: {line}");
        }
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            theirs.then_some(PERSON),
            "{case}"
        );
        assert!(!unfinished(&root), "{case}");
    }

    // Another member's change, its instance's reconnect failed: as before this slice.
    let host = FakeHost::new(&temp.path().join("work-package"));
    let root = running(temp.path(), "package", &host, APPLIES);
    let (file, _) = changed_file(temp.path(), &root);
    answers(
        &host,
        QUIET,
        Some(reconnect(Some("input_backend_open_failed"))),
    );
    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    assert!(line.get("backends").is_none(), "{line}");
}

/// The self-check of a reconnect whose first frame came and failed its check, which names no code.
fn frame_refused() -> SchedulingResumeSelfCheck {
    let mut check = reconnect(None);
    check.capture.ok = false;
    check.capture.width = None;
    check.capture.height = None;
    check
}

/// What a resume answers whose reconnect was deferred: no failure, and nothing seen of either side.
fn deferred() -> SchedulingResumeSelfCheck {
    SchedulingResumeSelfCheck {
        failure_code: None,
        ..reconnect(Some("deferred"))
    }
}

// Fix round 1. Goes red when a failure of the open that no list names (its thread ended, its close
// failed), or a first frame that failed its check, answers done; and when one of the reasons that say
// nothing of the backends, or a deferred reconnect, is taken for them.
#[test]
fn hot4_t3_only_the_listed_reasons_say_nothing_of_the_backends() {
    let temp = TempDir::new().expect("tempdir");
    let coded =
        |code: &'static str, opened: Value| (code, reconnect(Some(code)), opened, Some(code));
    for (case, check, opened, cause) in [
        coded("execution_session_panicked", json!(false)),
        coded("execution_session_response_lost", json!(false)),
        coded("input_backend_close_failed", json!(false)),
        (
            "frame",
            frame_refused(),
            json!(false),
            Some("capture_check_failed"),
        ),
        coded("instance_not_running", Value::Null),
        coded("emulator_device_unrecognized", Value::Null),
        coded("device_in_use", Value::Null),
        coded("device_asleep", Value::Null),
        ("deferred", deferred(), Value::Null, None),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        answers(&host, BACKENDS, Some(check));

        let (line, exit) = replace(&host, &root, &file);
        let refused = opened == json!(false);
        assert_eq!(exit, u8::from(refused), "{case}: {line}");
        assert_eq!(line["backends"]["opened"], opened, "{case}: {line}");
        assert_eq!(line["backends"]["cause"], json!(cause), "{case}: {line}");
        assert!(line["backends"]["note"].is_string(), "{case}: {line}");
        if refused {
            let cause = cause.expect("what the backends failed at");
            assert_eq!(
                top_value(&line, "install_refusal"),
                "post_check_failed",
                "{case}: {line}"
            );
            assert!(link_of(&line["outcome"], cause).is_some(), "{case}: {line}");
            assert_eq!(
                line["next"]["config_restore"], line["backends"]["change_back"],
                "{case}: {line}"
            );
        } else {
            assert!(line.get("next").is_none(), "{case}: {line}");
        }
        assert_eq!(config_of(&root), changed, "{case}");
        assert!(!unfinished(&root), "{case}");
    }
}

// Fix round 1: a file that changes backends an instruction had set drops the instruction, so the command
// ends before its own release and `next` names the `release-hold`. Goes red when that `release-hold`
// answers done though the new backends did not open, when it does not name what a reconnect failed at,
// and when the way back to a dropped backend instruction is in one command with another key.
#[test]
fn hot4_t4_the_release_hold_of_a_change_that_kept_its_hold_says_whether_its_backends_opened() {
    let temp = TempDir::new().expect("tempdir");
    let key = |member: &str| format!("instance.{ID_A}.{member}");
    let dropped = [
        (changed_key(), "\"stop_emulator\"".to_owned()),
        (key("touch_backend"), "\"minitouch\"".to_owned()),
    ];
    for (case, failure, opened) in [
        ("failed", Some("input_backend_open_failed"), json!(false)),
        ("stopped", Some("instance_not_running"), Value::Null),
        ("opened", None, json!(true)),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        *host.runtime.instructions.borrow_mut() = dropped.to_vec();
        host.runtime
            .drops_at_apply
            .borrow_mut()
            .extend(dropped.iter().map(|(key, _)| key.clone()));
        answers(&host, BACKENDS, Some(reconnect(failure)));

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            line["failed_checks"],
            json!(["instructions"]),
            "{case}: {line}"
        );
        assert!(line.get("backends").is_none(), "{case}: {line}");
        let set =
            |(key, value): &(String, String)| json!(["config", "set", format!("{key}={value}")]);
        let revert = &line["optional_revert"];
        assert_eq!(revert["config_set"], set(&dropped[0]), "{case}: {line}");
        assert_eq!(
            revert["config_set_backends"],
            set(&dropped[1]),
            "{case}: {line}"
        );
        let release = line["next"]["release_hold"].clone();
        let reason = release[1].as_str().expect("the hold's reason").to_owned();
        assert_eq!(release, json!(["release-hold", reason]), "{case}: {line}");
        let backup = new_journals(&root, &before)[0].1["inputs"]["backup"].clone();

        let (released, exit) = rescue_line(&host, &root, "release-hold", json!({"reason": reason}));
        assert_eq!(exit, u8::from(opened == json!(false)), "{case}: {released}");
        let said = &released["backends"];
        assert_eq!(said["alias"], TARGET, "{case}: {released}");
        assert_eq!(said["opened"], opened, "{case}: {released}");
        let failed = failure.map(|cause| json!([{"alias": TARGET, "cause": cause}]));
        assert_eq!(
            released["hold"]["release"]["selfchecks_failed"],
            json!(failed),
            "{case}: {released}"
        );
        let restore = json!(["config", "restore", backup]);
        if opened == json!(false) {
            assert_eq!(
                top_value(&released, "install_refusal"),
                "post_check_failed",
                "{case}: {released}"
            );
            assert_eq!(
                released["failed_checks"],
                json!(["selfcheck"]),
                "{case}: {released}"
            );
            assert_eq!(
                released["next"],
                json!({"config_restore": restore}),
                "{case}: {released}"
            );
        } else {
            assert_eq!(
                top_code(&released),
                "install_command_done",
                "{case}: {released}"
            );
            assert!(released.get("next").is_none(), "{case}: {released}");
            assert_eq!(
                said.get("change_back"),
                opened.is_null().then_some(&restore),
                "{case}: {released}"
            );
        }
        // The hold is handed back either way, the file in place, nothing restarted or unfinished.
        assert_eq!(released["hold"]["kept"], json!(false), "{case}: {released}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
        assert_eq!(config_of(&root), changed, "{case}");
        assert!(!restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(!unfinished(&root), "{case}");
    }
}

// Fix round 1. Goes red when a change refused for the instance's fence names no way out, or names its
// commands in no order; a change refused for anything else has none.
#[test]
fn hot4_t5_a_change_refused_for_a_fence_names_the_way_out_in_order() {
    let temp = TempDir::new().expect("tempdir");
    for (case, answer, fenced) in [
        ("fenced", FakeChange::Fenced(TARGET), true),
        ("busy", FakeChange::Refused("instance_not_quiet"), false),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, APPLIES);
        let old = config_of(&root);
        let (file, _) = changed_file(temp.path(), &root);
        host.runtime
            .changes
            .borrow_mut()
            .extend([FakeChange::Changed(TARGET, BACKENDS), answer]);

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target",
            "{case}: {line}"
        );
        let out = &line["way_out"];
        if fenced {
            assert_eq!(
                out["steps"],
                json!([["down"], again(&file), ["up"]]),
                "{case}: {line}"
            );
            assert!(out["note"].is_string(), "{case}: {line}");
        } else {
            assert!(out.is_null(), "{case}: {line}");
        }
        assert_eq!(config_of(&root), old, "{case}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
        assert!(!unfinished(&root), "{case}");
    }
}

/// Since 0.12.200: the member that says which emulator the entry is, and what a Runtime declares that
/// answers both emulators when it is asked.
const NUMBER: &[&str] = &["instance_index"];
const ANSWERS_THE_DEVICE: [u64; 2] = [12, 46];

/// An emulator of the vendor's tool, running.
fn emulator(index: u16, name: &str) -> InstanceDeviceView {
    InstanceDeviceView {
        kind: InstanceDeviceKind::Emulator,
        system: None,
        instance_index: Some(index),
        instance_name: Some(name.to_owned()),
        running: Some(true),
    }
}

/// The emulator of [`TARGET`] under another number, now named `name`.
fn renumbered(name: &str) -> InstanceDeviceChange {
    InstanceDeviceChange::between(emulator(3, "neutral-one"), emulator(7, name))
}

// Goes red when the pause is lifted though the emulator under the new number may be another one, when it
// is kept though both have one name, when the answer does not say why or how to go on, when the kept
// pause cannot be ended by the command `next` names, and when a Runtime is asked what it does not know.
#[test]
fn renumber_l1_the_pause_is_handed_back_only_when_both_emulators_have_one_name() {
    let temp = TempDir::new().expect("tempdir");
    for (case, client, device, same_name) in [
        (
            "one-name",
            ANSWERS_THE_DEVICE,
            Some(renumbered("neutral-one")),
            json!(true),
        ),
        (
            "two-names",
            ANSWERS_THE_DEVICE,
            Some(renumbered("neutral-two")),
            json!(false),
        ),
        ("not-said", ANSWERS_THE_DEVICE, None, Value::Null),
        ("not-asked", [12, 45], None, Value::Null),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, client);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        *host.runtime.device.borrow_mut() = device.clone();
        answers(&host, NUMBER, Some(reconnect(None)));

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{case}: {line}");
        assert_eq!(
            host.runtime.devices_asked.get(),
            usize::from(client == ANSWERS_THE_DEVICE),
            "{case}"
        );
        assert_eq!(config_of(&root), changed, "{case}");
        assert_eq!(line["changed"]["quiet"], json!(true), "{case}: {line}");
        let said = &line["device"];
        assert_eq!(said["alias"], TARGET, "{case}: {line}");
        assert_eq!(said["same_name"], same_name, "{case}: {line}");
        assert_eq!(
            said["to"],
            json!(device.as_ref().map(|device| &device.to)),
            "{case}: {line}"
        );
        let reason = hold_reason(&host);
        let mut expected = vec![
            "dry run".to_owned(),
            format!("pause {TARGET} {reason}"),
            "apply".to_owned(),
        ];
        let kept = same_name != json!(true);
        if !kept {
            expected.push(format!("resume {TARGET}"));
        }
        assert_eq!(request_words(&host), expected, "{case}");
        assert_eq!(line["hold"]["kept"], json!(kept), "{case}: {line}");
        assert_eq!(
            host.runtime.pause_of(TARGET),
            kept.then(|| reason.clone()),
            "{case}"
        );
        assert!(!unfinished(&root), "{case}");
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{case}: {written:?}");
        let journal = &written[0].1;
        assert_eq!(
            step_of(journal, "release_hold")["state"],
            "done",
            "{case}: {journal}"
        );
        if !kept {
            assert!(said.get("note").is_none(), "{case}: {line}");
            assert!(line.get("next").is_none(), "{case}: {line}");
            continue;
        }
        assert!(said["note"].is_string(), "{case}: {line}");
        assert_eq!(
            said["change_back"],
            json!(["config", "restore", journal["inputs"]["backup"]]),
            "{case}: {line}"
        );
        assert_eq!(
            line["next"]["release_hold"],
            json!(["release-hold", reason]),
            "{case}: {line}"
        );

        let (released, exit) = rescue_line(&host, &root, "release-hold", json!({"reason": reason}));
        assert_eq!(exit, 0, "{case}: {released}");
        assert_eq!(released["hold"]["kept"], json!(false), "{case}: {released}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
        assert!(!restarted(&host), "{case}: {:?}", request_words(&host));
        assert!(!unfinished(&root), "{case}");
    }
}

// Goes red when a number the vendor's tool does not report, or one another entry has, restarts the
// Runtime, leaves the new file in place, or leaves the instance paused.
#[test]
fn renumber_l2_a_refused_number_puts_the_file_back_and_hands_the_pause_back() {
    let temp = TempDir::new().expect("tempdir");
    for problem in ["discovery_failed", "candidate_invalid"] {
        let host = FakeHost::new(&temp.path().join(format!("work-{problem}")));
        let root = running(temp.path(), problem, &host, ANSWERS_THE_DEVICE);
        let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
        let (file, _) = changed_file(temp.path(), &root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, NUMBER),
            FakeChange::Refused(problem),
        ]);

        let (line, exit) = replace(&host, &root, &file);
        assert_eq!(exit, 1, "{problem}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target",
            "{problem}: {line}"
        );
        let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
        assert_eq!(
            refused["values"]["instance_change_problem"], problem,
            "{line}"
        );
        assert!(line.get("device").is_none(), "{problem}: {line}");
        assert_eq!(line["hold"]["kept"], json!(false), "{problem}: {line}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{problem}");
        assert!(!restarted(&host), "{problem}: {:?}", request_words(&host));
        assert_eq!(
            fs::read(root.join("actingd.config.json")).expect("the configuration"),
            old,
            "{problem}"
        );
        assert!(!unfinished(&root), "{problem}");
    }
}

// The apply's answer never came. Found in effect by `op resume`, nobody knows which emulator it is: the
// pause stays, and the answer says so. Sent again and answered with one name, the pause is handed back.
// Goes red when an answer that never came counts as one name.
#[test]
fn renumber_l3_op_resume_keeps_the_pause_unless_the_runtime_said_one_name() {
    let temp = TempDir::new().expect("tempdir");
    for (case, in_use) in [("in-use", true), ("sent-again", false)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, ANSWERS_THE_DEVICE);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        *host.runtime.device.borrow_mut() = Some(renumbered("neutral-one"));
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, NUMBER),
            FakeChange::Lost { applied: false },
            FakeChange::Changed(TARGET, NUMBER),
        ]);
        let (line, exit) = replace(&host, &root, &file);
        assert_ne!(exit, 0, "{case}: {line}");
        assert_eq!(
            top_code(&line),
            "install_operation_interrupted",
            "{case}: {line}"
        );
        let reason = hold_reason(&host);
        if in_use {
            *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
        }

        let id = new_journals(&root, &before)[0].0.clone();
        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 0, "{case}: {resumed}");
        assert_eq!(config_of(&root), changed, "{case}");
        assert_eq!(resumed["hold"]["kept"], json!(in_use), "{case}: {resumed}");
        assert_eq!(
            host.runtime.pause_of(TARGET),
            in_use.then_some(reason),
            "{case}"
        );
        assert_eq!(
            resumed["device"]["same_name"],
            if in_use { Value::Null } else { json!(true) },
            "{case}: {resumed}"
        );
        assert!(!unfinished(&root), "{case}");
    }
}

// The instance is paused by a person already: the operation sets no pause of its own, so it keeps none,
// whatever the emulator is named, and theirs stays. Goes red when the answer names a release of a pause
// that is not the operation's.
#[test]
fn renumber_l4_another_partys_pause_is_never_said_to_be_the_operations() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "theirs", &host, ANSWERS_THE_DEVICE);
    let (file, changed) = changed_file(temp.path(), &root);
    host.runtime.pause_as(TARGET, PERSON);
    *host.runtime.device.borrow_mut() = Some(renumbered("neutral-two"));
    answers(&host, NUMBER, None);

    let (line, exit) = replace(&host, &root, &file);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(config_of(&root), changed);
    assert_eq!(line["device"]["same_name"], json!(false), "{line}");
    assert_eq!(line["hold"]["kept"], json!(false), "{line}");
    assert!(line.get("next").is_none(), "{line}");
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(PERSON));
    assert!(!restarted(&host), "{:?}", request_words(&host));
    assert!(!unfinished(&root));
}

/// The number of the step `apply_change` of a change that holds its instance: after the pause, the stage
/// and the swap.
const APPLY_STEP: usize = 4;

// The apply's answer never came and the Runtime is gone when `op resume` takes the change for made: its
// next start reads the file, and nobody has said which emulator that puts the instance on. With none
// running still, the release step refuses as it does for any hold; with one started by another hand
// between the two steps, the operation is done. Either way the pause stays, the answer says to look
// first and how to go on, and the release-hold it names ends the pause. Goes red when the answer says
// nothing of the emulator, and when the pause is handed back before anybody looked.
#[test]
fn renumber_l5_with_no_runtime_op_resume_says_to_look_and_the_pause_stays() {
    let temp = TempDir::new().expect("tempdir");
    for (case, started_since) in [("gone", false), ("started-since", true)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), case, &host, ANSWERS_THE_DEVICE);
        let (file, changed) = changed_file(temp.path(), &root);
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, NUMBER),
            FakeChange::Lost { applied: false },
        ]);
        let (line, exit) = replace(&host, &root, &file);
        assert_ne!(exit, 0, "{case}: {line}");
        let reason = hold_reason(&host);
        let id = new_journals(&root, &before)[0].0.clone();
        host.runtime.running.set(false);
        if started_since {
            host.crash_after.set(Some(APPLY_STEP));
            let (stopped, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
            assert_ne!(exit, 0, "{case}: {stopped}");
            assert!(unfinished(&root), "{case}");
            host.runtime.restart_restored();
        }

        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        assert_eq!(exit, u8::from(!started_since), "{case}: {resumed}");
        if !started_since {
            assert_eq!(
                top_value(&resumed, "install_refusal"),
                "runtime_not_running",
                "{case}: {resumed}"
            );
        }
        let journal = journal_of(&root, &id);
        assert_eq!(
            step_of(&journal, "apply_change")["state"],
            "done",
            "{case}: {journal}"
        );
        let said = &resumed["device"];
        assert_eq!(said["alias"], TARGET, "{case}: {resumed}");
        assert_eq!(said["same_name"], Value::Null, "{case}: {resumed}");
        assert!(said.get("to").is_none(), "{case}: {resumed}");
        assert!(
            said["note"]
                .as_str()
                .is_some_and(|note| note.contains("no Runtime ran")),
            "{case}: {resumed}"
        );
        assert_eq!(
            said["change_back"],
            json!(["config", "restore", journal["inputs"]["backup"]]),
            "{case}: {resumed}"
        );
        assert_eq!(resumed["hold"]["kept"], json!(true), "{case}: {resumed}");
        assert_eq!(
            resumed["next"]["release_hold"],
            json!(["release-hold", reason]),
            "{case}: {resumed}"
        );
        assert_eq!(config_of(&root), changed, "{case}");
        assert!(!unfinished(&root), "{case}");

        if !started_since {
            host.runtime.restart_restored();
        }
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            Some(reason.as_str()),
            "{case}"
        );
        let (released, exit) = rescue_line(&host, &root, "release-hold", json!({"reason": reason}));
        assert_eq!(exit, 0, "{case}: {released}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{case}");
    }
}
