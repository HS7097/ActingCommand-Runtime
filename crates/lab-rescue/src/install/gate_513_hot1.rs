// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 hot slice 1 (contracts/install-cli.md, "Without a restart", "Removing an instance",
// "Replacing the configuration without a restart", "The base, looked at again"): what the changes a
// running Runtime applies without a restart left open in the rescue module. Every root has the
// configuration of a production one: two emulator applications and an application on an Android
// handset (`production`), its Runtime running all three; the machine is the fake host of `fixture.rs`
// with the helpers of `gate_513_b1_3b`. The handset's own two files are in `gate_513_b1_h2` (t14, t15).
// - `hot1_t1_a_file_put_back_by_hand_ends_what_was_refused`: the apply of an addition, a removal and a
//   changed entry gets no answer, a person copies the kept file back over the live one, `op resume`:
//   the Runtime refuses the change, the operation ends with that refusal and its own pause handed back,
//   nothing unfinished;
// - `hot1_t2_a_file_put_back_by_hand_takes_no_restart`: the file put back while the command still
//   runs, the apply refused with the problem the restart answers: no restart follows (the candidate is
//   gone), the command is named again;
// - `hot1_t3_op_resume_never_swaps_over_another_hands_configuration`: each kind stopped before its
//   swap; the live file changed since is `config_base_changed`, left as that hand wrote it, the pause
//   handed back and nothing unfinished; unchanged, the operation goes on to its end;
// - `hot1_t4_a_change_while_the_command_runs_is_not_swapped_over`: another hand's change after the hold
//   is seen in the first run too;
// - `hot1_t5_an_addition_that_restarts_is_stopped_the_same_way`: on the restart path, before the close
//   (nothing closed, every pause handed back), while the close it began is not recorded done and the
//   Runtime still answers (fix round 1: the start named), and after it (the start and the release
//   named);
// - `hot1_t6_a_dropped_instruction_names_its_config_set`: applied in place and with the instance held;
//   fix round 1: beside `next`, in a member that says it is optional.
// Fix round 1:
// - `hot1_t7_a_file_a_person_put_back_lets_the_return_start_the_runtime`: an addition and a replaced
//   configuration on the restart path whose new file does not start, a person copying the kept file
//   back before the automatic return does, while the command runs or once it stopped: the return goes
//   on to its start on that file; a start that ends too names the start and the release;
// - `hot1_t8_op_resume_with_no_runtime_reads_the_live_file`: each kind's apply with no answer, the
//   Runtime gone, the kept file copied back or another configuration written: `op resume` never says
//   done, leaves that file, names the start and the release of the pause that waits for it.
// No device, no emulator, no sleep; every root is a temporary folder with neutral files.

use super::files;
use super::fixture::{FakeChange, FakeHost, FakeStart, Skip, tree, word, write_json};
use super::gate_513_b1_3b::{
    APPLIES, ID_A, ID_B, OTHER, TARGET, config_of, file_hash, journal_of, journals, link_of,
    new_journals, remove, request_words, rescue_line, running, step_kinds, step_of, top_code,
    top_value, unfinished,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
/// The application id the game root declares for [`SERVER`].
const DECLARED: &str = "neutral.application";
/// The application on the handset, and the alias the additions add.
const HANDSET: &str = "neutral.handset";
const ID_HANDSET: &str = "instance_0000000000000000000000000000000c";
const ADDED: &str = "neutral.added";
/// The `runtime-client` range of a Runtime that applies no change.
const BEFORE: [u64; 2] = [12, 20];
/// A member the Runtime takes in place, and one it takes only while the instance is quiet.
const IN_PLACE: &[&str] = &["idle"];
const QUIET: &[&str] = &["startup_package"];
/// The step of the restart path that starts the new file: after the pause, the close, the stage and
/// the swap.
const NEW_START: usize = 5;

/// What the tests ask of the running Runtime without a restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Add,
    Remove,
    /// An entry changed in a member that needs the instance quiet.
    Change,
}

const ALL: [Asked; 3] = [Asked::Add, Asked::Remove, Asked::Change];

impl Asked {
    /// Whether the operation pauses its one instance first (its first step).
    fn holds(self) -> bool {
        self != Self::Add
    }

    /// The step that swaps the configuration in: after the pause, if any, and the stage.
    fn swap_step(self) -> usize {
        if self.holds() { 3 } else { 2 }
    }

    /// How the fake Runtime answers this change's requests while the file is the one asked about.
    fn judged(self) -> FakeChange {
        match self {
            Self::Add | Self::Remove => FakeChange::Judged(Skip::Nothing),
            Self::Change => FakeChange::Changed(TARGET, QUIET),
        }
    }

    /// Asks it of `root`; the file the change puts in place lies below `base`.
    fn ask(self, host: &FakeHost, base: &Path, root: &Path) -> (Value, u8) {
        match self {
            Self::Add => add(host, root),
            Self::Remove => remove(host, root),
            Self::Change => replace(host, root, &changed_file(base, root)),
        }
    }
}

/// A root of [`running`] (its Runtime manifest declaring `runtime-client` `client`) with the
/// configuration of a production one: beside the two emulator applications one on an Android handset,
/// in both places of the file, and a standard-pack root whose game root declares [`DECLARED`]. The
/// Runtime runs all three and uses the file.
fn production(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> PathBuf {
    let root = running(base, name, host, client);
    let packs = base.join(format!("{name}-packs"));
    let mut config = config_of(&root);
    config["standard_packs"] = json!({"root": packs});
    let handset = json!({
        "alias": HANDSET,
        "instance_id": ID_HANDSET,
        "application_id": DECLARED,
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb",
        "device": {"kind": "handset", "transport": "usb"},
    });
    let mut row = config["policy"]["facts"]["instances"][0].clone();
    row["instance_id"] = json!(HANDSET);
    for (pointer, member) in [("/instances", handset), ("/policy/facts/instances", row)] {
        config
            .pointer_mut(pointer)
            .and_then(Value::as_array_mut)
            .expect("the instances")
            .push(member);
    }
    write_json(&root.join(CONFIG), &config);
    let game_root = packs.join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    write_json(
        &game_root.join("bundle.json"),
        &json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": [{
                "package_id": "neutral.pack",
                "server": SERVER,
                "entry_task_id": "neutral.entry",
                "path": "packs/neutral.pack",
                "file_count": 1,
                "byte_count": 2,
            }],
        }),
    );
    write_json(
        &game_root.join("applications.json"),
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": DECLARED}},
        }),
    );
    host.runtime.boot(&[TARGET, OTHER, HANDSET]);
    host.runtime
        .instance_ids
        .borrow_mut()
        .insert(HANDSET.to_owned(), ID_HANDSET.to_owned());
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    root
}

/// `instance add` of [`ADDED`], an emulator's at the index 2.
fn add(host: &FakeHost, root: &Path) -> (Value, u8) {
    rescue_line(
        host,
        root,
        "instance add",
        json!({
            "alias": ADDED,
            "game": GAME,
            "server": SERVER,
            "mumu_index": 2,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    )
}

/// The configuration of `root` with the entry of [`TARGET`] changed, written below `base`.
fn changed_file(base: &Path, root: &Path) -> PathBuf {
    let mut config = config_of(root);
    config["instances"][0]["idle"] = json!({"action": "none"});
    let path = base.join("changed.json");
    write_json(&path, &config);
    path
}

fn replace(host: &FakeHost, root: &Path, file: &Path) -> (Value, u8) {
    rescue_line(host, root, "config replace", json!({"file": word(file)}))
}

fn resume(host: &FakeHost, root: &Path, id: &str) -> (Value, u8) {
    rescue_line(host, root, "op resume", json!({"op": id}))
}

fn bytes_of(root: &Path) -> Vec<u8> {
    fs::read(root.join(CONFIG)).expect("the configuration")
}

/// The one operation written since `before`.
fn the_operation(root: &Path, before: &[(String, Value)]) -> (String, Value) {
    let written = new_journals(root, before);
    assert_eq!(written.len(), 1, "{written:?}");
    written.into_iter().next().expect("the operation")
}

/// A person copies the file the operation `journal` kept back over the live one.
fn put_back_by_hand(root: &Path, journal: &Value) {
    let kept = journal["inputs"]["backup"].as_str().expect("the kept file");
    fs::copy(kept, root.join(CONFIG)).expect("copied back by hand");
}

/// Another hand changes the live file: a member of the other emulator's entry; the bytes it leaves.
fn change_by_hand(root: &Path) -> Vec<u8> {
    let mut config = config_of(root);
    config["instances"][1]["start_emulator"] = json!(true);
    write_json(&root.join(CONFIG), &config);
    bytes_of(root)
}

/// The files the swaps of the operations kept.
fn kept_files(root: &Path) -> Vec<String> {
    tree(root)
        .into_keys()
        .filter(|name| name.starts_with(CONFIG) && name.contains(".prev-"))
        .collect()
}

/// Whether an answer names `refusal` anywhere.
fn names_refusal(line: &Value, refusal: &str) -> bool {
    line.to_string()
        .contains(&format!("\"install_refusal\":\"{refusal}\""))
}

/// No instance of the configuration, and not the whole Runtime, is paused.
fn assert_nothing_paused(host: &FakeHost, label: &str) {
    for alias in [TARGET, OTHER, HANDSET] {
        assert_eq!(host.runtime.pause_of(alias), None, "{label}: {alias}");
    }
    assert!(host.runtime.global_pause.borrow().is_none(), "{label}");
}

/// Whether the Runtime was stopped or started.
fn restarted(host: &FakeHost) -> bool {
    request_words(host)
        .iter()
        .any(|call| call == "shutdown" || call.starts_with("spawn"))
}

#[test]
fn hot1_t1_a_file_put_back_by_hand_ends_what_was_refused() {
    let temp = TempDir::new().expect("tempdir");
    for asked in ALL {
        let label = format!("{asked:?}");
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = production(temp.path(), &label, &host, APPLIES);
        let old = bytes_of(&root);
        let before = journals(&root);
        host.runtime
            .changes
            .borrow_mut()
            .extend([asked.judged(), FakeChange::Lost { applied: false }]);
        let (line, exit) = asked.ask(&host, temp.path(), &root);
        assert_ne!(exit, 0, "{label}: {line}");
        assert_eq!(
            top_code(&line),
            "install_operation_interrupted",
            "{label}: {line}"
        );
        let (id, journal) = the_operation(&root, &before);
        assert_ne!(bytes_of(&root), old, "{label}: the file is swapped in");
        put_back_by_hand(&root, &journal);

        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 1, "{label}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target",
            "{label}: {line}"
        );
        let refused = link_of(&line["outcome"], "instance_change_refused")
            .unwrap_or_else(|| panic!("{label}: the Runtime's refusal: {line}"));
        assert_eq!(
            refused["values"]["instance_change_problem"], "config_changed",
            "{label}: {line}"
        );
        assert!(
            !names_refusal(&line, "swap_not_reversed"),
            "{label}: {line}"
        );
        // The file as the hand left it, nothing under way, nothing paused or restarted.
        assert_eq!(bytes_of(&root), old, "{label}");
        assert!(!unfinished(&root), "{label}");
        assert_nothing_paused(&host, &label);
        assert!(!restarted(&host), "{label}: {:?}", request_words(&host));
        if asked.holds() {
            assert_eq!(line["hold"]["kept"], json!(false), "{label}: {line}");
            assert_eq!(
                line["hold"]["release"]["resumed"],
                json!([TARGET]),
                "{label}: {line}"
            );
        }
        let journal = journal_of(&root, &id);
        let swap = step_of(&journal, "swap_file");
        assert_eq!(swap["state"], "undone", "{label}: {journal}");
        assert_eq!(
            swap["evidence"],
            json!({"put_back": true, "by_hand": true}),
            "{label}: {journal}"
        );
        let applied = step_of(&journal, "apply_change");
        assert_eq!(applied["state"], "done", "{label}: {journal}");
        assert_eq!(
            applied["evidence"]["put_back"],
            json!(true),
            "{label}: {journal}"
        );
    }
}

#[test]
fn hot1_t2_a_file_put_back_by_hand_takes_no_restart() {
    let temp = TempDir::new().expect("tempdir");
    for asked in ALL {
        let label = format!("{asked:?}");
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = production(temp.path(), &label, &host, APPLIES);
        let old = bytes_of(&root);
        let before = journals(&root);
        {
            let (watched, swapped) = (root.clone(), asked.swap_step());
            *host.on_step.borrow_mut() = Some(Box::new(move |n| {
                if n == swapped {
                    let (_, journal) = journals(&watched).pop().expect("the journal");
                    put_back_by_hand(&watched, &journal);
                }
            }));
        }
        host.runtime
            .changes
            .borrow_mut()
            .extend([asked.judged(), FakeChange::Refused("unsupported_change")]);
        let (line, exit) = asked.ask(&host, temp.path(), &root);
        host.on_step.replace(None);
        assert_eq!(exit, 1, "{label}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target",
            "{label}: {line}"
        );
        assert!(!restarted(&host), "{label}: {:?}", request_words(&host));
        assert_eq!(bytes_of(&root), old, "{label}");
        assert!(!unfinished(&root), "{label}");
        assert_nothing_paused(&host, &label);
        let (_, journal) = the_operation(&root, &before);
        assert_eq!(
            step_of(&journal, "apply_change")["evidence"]["by_hand"],
            json!(true),
            "{label}: {journal}"
        );

        // The command again, never the candidate that went with the file.
        let next = &line["next"];
        match asked {
            Asked::Add => {
                let again = next["instance_add"].as_array().cloned().unwrap_or_default();
                assert_eq!(
                    again.get(..3),
                    Some([json!("instance"), json!("add"), json!(ADDED)].as_slice()),
                    "{line}"
                );
            }
            Asked::Remove => assert_eq!(
                *next,
                json!({"instance_remove": ["instance", "remove", TARGET]}),
                "{line}"
            ),
            Asked::Change => {
                let file =
                    fs::canonicalize(temp.path().join("changed.json")).expect("the file's path");
                assert_eq!(
                    *next,
                    json!({"config_replace": ["config", "replace", files::plain(&file)]}),
                    "{line}"
                );
            }
        }
    }
}

#[test]
fn hot1_t3_op_resume_never_swaps_over_another_hands_configuration() {
    let temp = TempDir::new().expect("tempdir");
    // Each step before the swap: the pause, when there is one, and the stage.
    for asked in ALL {
        for stop in 1..asked.swap_step() {
            for changed in [true, false] {
                let label = format!("{asked:?}-{stop}-{changed}");
                let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
                let root = production(temp.path(), &label, &host, APPLIES);
                let before = journals(&root);
                host.runtime
                    .changes
                    .borrow_mut()
                    .extend([asked.judged(), asked.judged()]);
                host.crash_after.set(Some(stop));
                let (line, exit) = asked.ask(&host, temp.path(), &root);
                assert_ne!(exit, 0, "{label}: {line}");
                let (id, _) = the_operation(&root, &before);
                assert!(unfinished(&root), "{label}");
                if !changed {
                    let (line, exit) = resume(&host, &root, &id);
                    assert_eq!(exit, 0, "{label}: {line}");
                    assert!(!unfinished(&root), "{label}");
                    assert_eq!(kept_files(&root).len(), 1, "{label}");
                    let journal = journal_of(&root, &id);
                    assert_eq!(
                        step_of(&journal, "apply_change")["evidence"]["verified"]["failed"],
                        json!([]),
                        "{label}: {journal}"
                    );
                    continue;
                }

                let theirs = change_by_hand(&root);
                let (line, exit) = resume(&host, &root, &id);
                assert_eq!(exit, 1, "{label}: {line}");
                assert_eq!(
                    top_value(&line, "install_refusal"),
                    "config_base_changed",
                    "{label}: {line}"
                );
                assert!(
                    top_value(&line, "path")
                        .as_str()
                        .is_some_and(|path| path.ends_with(CONFIG)),
                    "{label}: {line}"
                );
                // That hand's file whole, nothing swapped, applied, paused or left under way.
                assert_eq!(bytes_of(&root), theirs, "{label}");
                assert_eq!(kept_files(&root), Vec::<String>::new(), "{label}");
                assert!(!unfinished(&root), "{label}");
                assert!(
                    !request_words(&host).iter().any(|call| call == "apply"),
                    "{label}: {:?}",
                    request_words(&host)
                );
                assert_nothing_paused(&host, &label);
                if asked.holds() {
                    assert_eq!(line["hold"]["kept"], json!(false), "{label}: {line}");
                }
                assert!(line.get("next").is_none(), "{label}: {line}");
                let journal = journal_of(&root, &id);
                for kind in ["swap_file", "apply_change"] {
                    assert_eq!(
                        step_of(&journal, kind)["state"],
                        "planned",
                        "{label}: {journal}"
                    );
                }
            }
        }
    }
}

#[test]
fn hot1_t4_a_change_while_the_command_runs_is_not_swapped_over() {
    let temp = TempDir::new().expect("tempdir");
    for asked in ALL {
        let label = format!("{asked:?}");
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = production(temp.path(), &label, &host, APPLIES);
        let before = journals(&root);
        // Right before the swap: once the candidate is staged.
        {
            let (watched, staged) = (root.clone(), asked.swap_step() - 1);
            *host.on_step.borrow_mut() = Some(Box::new(move |n| {
                if n == staged {
                    change_by_hand(&watched);
                }
            }));
        }
        host.runtime
            .changes
            .borrow_mut()
            .extend([asked.judged(), asked.judged()]);
        let (line, exit) = asked.ask(&host, temp.path(), &root);
        host.on_step.replace(None);
        assert_eq!(exit, 1, "{label}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_base_changed",
            "{label}: {line}"
        );
        let config = config_of(&root);
        assert_eq!(
            config["instances"][1]["start_emulator"],
            json!(true),
            "{label}: that hand's change stays"
        );
        assert_eq!(
            config["instances"].as_array().map(Vec::len),
            Some(3),
            "{label}: nothing of the candidate"
        );
        assert!(
            config["instances"][0].get("idle").is_none(),
            "{label}: nothing of the candidate"
        );
        assert!(!restarted(&host), "{label}: {:?}", request_words(&host));
        assert_nothing_paused(&host, &label);
        assert!(!unfinished(&root), "{label}");
        assert_eq!(new_journals(&root, &before).len(), 1, "{label}");
    }
}

#[test]
fn hot1_t5_an_addition_that_restarts_is_stopped_the_same_way() {
    let temp = TempDir::new().expect("tempdir");
    // Stopped after the pause, in the close, and after the close.
    for (label, stop) in [("paused", 1), ("closing", 1), ("closed", 2)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = production(temp.path(), label, &host, BEFORE);
        let before = journals(&root);
        host.crash_after.set(Some(stop));
        let (line, exit) = add(&host, &root);
        assert_ne!(exit, 0, "{label}: {line}");
        let (id, mut journal) = the_operation(&root, &before);
        assert_eq!(
            step_kinds(&journal)[..3],
            [
                ("pause", "done"),
                ("close", if stop == 2 { "done" } else { "planned" }),
                ("stage_file", "planned"),
            ],
            "{label}: {journal}"
        );
        if label == "closing" {
            // What a command that ended while its close waited leaves: the close begun, the Runtime
            // asked to stop and still answering.
            journal["steps"][1]["state"] = json!("started");
            write_json(
                &root
                    .join("install")
                    .join("operations")
                    .join(format!("{id}.json")),
                &journal,
            );
        }
        let asked = request_words(&host).len();
        let theirs = change_by_hand(&root);

        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 1, "{label}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_base_changed",
            "{label}: {line}"
        );
        assert_eq!(bytes_of(&root), theirs, "{label}");
        assert_eq!(kept_files(&root), Vec::<String>::new(), "{label}");
        assert!(!unfinished(&root), "{label}");
        let since = request_words(&host).split_off(asked);
        assert!(
            !since
                .iter()
                .any(|call| call == "shutdown" || call.starts_with("spawn")),
            "{label}: {since:?}"
        );
        if stop == 1 {
            // The Runtime answers: every pause of the hold handed back. One asked to stop may go
            // down yet: the start is named.
            assert!(host.runtime.running.get(), "{label}");
            assert_nothing_paused(&host, label);
            assert_eq!(line["hold"]["kept"], json!(false), "{label}: {line}");
            let next = if label == "closing" {
                json!({"start": ["up"]})
            } else {
                Value::Null
            };
            assert_eq!(line["next"], next, "{label}: {line}");
        } else {
            // It was: the answer names the start, and the release of the pauses that wait for it.
            assert!(!host.runtime.running.get(), "{label}");
            assert_eq!(line["hold"]["kept"], json!(true), "{label}: {line}");
            assert_eq!(line["next"]["start"], json!(["up"]), "{label}: {line}");
            assert_eq!(
                line["next"]["release_hold"],
                json!(["release-hold", journal["inputs"]["hold"]]),
                "{label}: {line}"
            );
        }
    }
}

#[test]
fn hot1_t6_a_dropped_instruction_names_its_config_set() {
    let temp = TempDir::new().expect("tempdir");
    let key = |id: &str, member: &str| format!("instance.{id}.{member}");
    // Two of the changed instance's go with the file, one of it and one of another instance stay.
    let dropped = [
        (key(ID_A, "idle.action"), "\"stop_emulator\""),
        (key(ID_A, "start_emulator"), "true"),
    ];
    let kept = [
        (key(ID_A, "stuck_recovery_cooldown_secs"), "601"),
        (key(ID_B, "idle.action"), "\"none\""),
    ];
    for (label, members) in [("in-place", IN_PLACE), ("held", QUIET)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = production(temp.path(), label, &host, APPLIES);
        let mut instructions = dropped
            .iter()
            .chain(&kept)
            .map(|(key, value)| (key.clone(), (*value).to_owned()))
            .collect::<Vec<_>>();
        instructions.sort();
        *host.runtime.instructions.borrow_mut() = instructions;
        host.runtime
            .drops_at_apply
            .borrow_mut()
            .extend(dropped.iter().map(|(key, _)| key.clone()));
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Changed(TARGET, members),
            FakeChange::Changed(TARGET, members),
        ]);

        let (line, exit) = replace(&host, &root, &changed_file(temp.path(), &root));
        assert_ne!(exit, 0, "{label}: {line}");
        assert!(names_refusal(&line, "post_check_failed"), "{label}: {line}");
        assert_eq!(
            line["failed_checks"],
            json!(["instructions"]),
            "{label}: {line}"
        );
        // One command, both keys with the values the instructions had; no key that stays.
        let mut words = vec![json!("config"), json!("set")];
        words.extend(
            dropped
                .iter()
                .map(|(key, value)| json!(format!("{key}={value}"))),
        );
        let revert = &line["optional_revert"];
        assert_eq!(revert["config_set"], Value::Array(words), "{label}: {line}");
        assert!(
            revert["note"]
                .as_str()
                .is_some_and(|note| note.starts_with("optional")),
            "{label}: {line}"
        );
        // `next` names only what is left to do: the release of the hold that stays, or nothing.
        if members == QUIET {
            assert!(line["next"]["release_hold"].is_array(), "{label}: {line}");
            assert!(line["next"].get("config_set").is_none(), "{label}: {line}");
        } else {
            assert!(line.get("next").is_none(), "{label}: {line}");
        }
        assert!(!unfinished(&root), "{label}");
    }
}

#[test]
fn hot1_t7_a_file_a_person_put_back_lets_the_return_start_the_runtime() {
    let temp = TempDir::new().expect("tempdir");
    for asked in [Asked::Add, Asked::Change] {
        // Put back while the command runs; once it stopped there; and with the return's own start
        // ending too (each start is tried twice).
        for (case, exits) in [("running", 2), ("stopped", 2), ("ends-too", 4)] {
            let label = format!("{asked:?}-{case}");
            let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
            let root = production(temp.path(), &label, &host, BEFORE);
            let old = bytes_of(&root);
            let before = journals(&root);
            for _ in 0..exits {
                host.runtime
                    .starts
                    .borrow_mut()
                    .push_back(FakeStart::Exits { code: 3 });
            }
            if case == "stopped" {
                host.crash_after.set(Some(NEW_START));
            } else {
                let watched = root.clone();
                *host.on_step.borrow_mut() = Some(Box::new(move |n| {
                    if n == NEW_START {
                        let (_, journal) = journals(&watched).pop().expect("the journal");
                        put_back_by_hand(&watched, &journal);
                    }
                }));
            }
            let (mut line, mut exit) = asked.ask(&host, temp.path(), &root);
            host.on_step.replace(None);
            let (id, journal) = the_operation(&root, &before);
            if case == "stopped" {
                assert_ne!(exit, 0, "{label}: {line}");
                assert!(!host.runtime.running.get(), "{label}");
                assert_eq!(
                    line["next"],
                    json!({"resume": ["op", "resume", id]}),
                    "{label}: {line}"
                );
                put_back_by_hand(&root, &journal);
                (line, exit) = resume(&host, &root, &id);
            }

            // The put-back is that hand's; the return went on to its start, nothing under way.
            assert_eq!(exit, 1, "{label}: {line}");
            assert!(
                !names_refusal(&line, "swap_not_reversed"),
                "{label}: {line}"
            );
            assert_eq!(bytes_of(&root), old, "{label}");
            assert!(!unfinished(&root), "{label}");
            assert_eq!(
                line["rollback"]["config_restored"],
                json!(true),
                "{label}: {line}"
            );
            let journal = journal_of(&root, &id);
            let swap = step_of(&journal, "swap_file");
            assert_eq!(swap["state"], "undone", "{label}: {journal}");
            assert_eq!(
                swap["evidence"],
                json!({"kept": [], "put_back": true, "by_hand": true}),
                "{label}: {journal}"
            );
            if case == "ends-too" {
                assert_eq!(
                    top_value(&line, "install_refusal"),
                    "runtime_start_failed",
                    "{label}: {line}"
                );
                assert!(!host.runtime.running.get(), "{label}");
                assert_eq!(line["hold"]["kept"], json!(true), "{label}: {line}");
                assert_eq!(line["next"]["start"], json!(["up"]), "{label}: {line}");
                assert_eq!(
                    line["next"]["release_hold"],
                    json!(["release-hold", journal["inputs"]["hold"]]),
                    "{label}: {line}"
                );
            } else {
                assert_eq!(
                    top_value(&line, "install_refusal"),
                    "config_rolled_back",
                    "{label}: {line}"
                );
                assert!(host.runtime.running.get(), "{label}");
                assert_nothing_paused(&host, &label);
                assert!(line.get("next").is_none(), "{label}: {line}");
            }
        }
    }
}

#[test]
fn hot1_t8_op_resume_with_no_runtime_reads_the_live_file() {
    let temp = TempDir::new().expect("tempdir");
    for asked in ALL {
        // The kept file copied back, or another configuration written over the operation's.
        for put_back in [true, false] {
            let label = format!("{asked:?}-{put_back}");
            let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
            let root = production(temp.path(), &label, &host, APPLIES);
            let before = journals(&root);
            host.runtime
                .changes
                .borrow_mut()
                .extend([asked.judged(), FakeChange::Lost { applied: false }]);
            let old = bytes_of(&root);
            let (line, exit) = asked.ask(&host, temp.path(), &root);
            assert_ne!(exit, 0, "{label}: {line}");
            let (id, journal) = the_operation(&root, &before);
            host.runtime.running.set(false);
            let left = if put_back {
                put_back_by_hand(&root, &journal);
                old
            } else {
                change_by_hand(&root)
            };
            let requests = request_words(&host);

            // Not done: refused naming the file, which stays as that hand left it.
            let (line, exit) = resume(&host, &root, &id);
            assert_eq!(exit, 1, "{label}: {line}");
            assert_eq!(
                top_value(&line, "install_refusal"),
                "config_base_changed",
                "{label}: {line}"
            );
            assert!(
                top_value(&line, "path")
                    .as_str()
                    .is_some_and(|path| path.ends_with(CONFIG)),
                "{label}: {line}"
            );
            assert_eq!(
                names_refusal(&line, "swap_not_reversed"),
                !put_back,
                "{label}: {line}"
            );
            assert_eq!(bytes_of(&root), left, "{label}");
            assert!(!unfinished(&root), "{label}");
            assert_eq!(request_words(&host), requests, "{label}");
            let ended = journal_of(&root, &id);
            let applied = step_of(&ended, "apply_change");
            assert_eq!(applied["state"], "done", "{label}: {ended}");
            assert_eq!(
                applied["evidence"]["put_back"],
                json!(put_back),
                "{label}: {ended}"
            );
            assert_eq!(
                applied["evidence"].get("by_hand").is_some(),
                put_back,
                "{label}: {ended}"
            );

            // The start, and the release of the one pause the operation set, which waits for it.
            let reason = &journal["inputs"]["hold"];
            let mut next = json!({"start": ["up"]});
            if asked.holds() {
                assert_eq!(line["hold"]["reason"], *reason, "{label}: {line}");
                assert_eq!(line["hold"]["kept"], json!(true), "{label}: {line}");
                next["release_hold"] = json!(["release-hold", reason]);
            } else {
                assert!(line.get("hold").is_none(), "{label}: {line}");
            }
            assert_eq!(line["next"], next, "{label}: {line}");

            // A Runtime started again restores that pause; the release named hands it back.
            host.runtime.restart_restored();
            if asked.holds() {
                assert_eq!(
                    host.runtime.pause_of(TARGET).as_deref(),
                    reason.as_str(),
                    "{label}"
                );
                let (released, exit) =
                    rescue_line(&host, &root, "release-hold", json!({"reason": reason}));
                assert_eq!(exit, 0, "{label}: {released}");
                assert_nothing_paused(&host, &label);
            } else {
                // Nothing of the addition took effect: its undo is not refused while that Runtime
                // runs, and leaves the file.
                let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
                assert_eq!(exit, 0, "{label}: {undone}");
                assert_eq!(bytes_of(&root), left, "{label}");
            }
        }
    }
}
