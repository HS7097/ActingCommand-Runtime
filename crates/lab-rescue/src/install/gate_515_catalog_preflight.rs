// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CATALOG-PREFLIGHT (the coordinator's work order of 12-17, items 2 and 4, and its
// fix round 1, items 2 and 3; contracts/install-cli.md, the composites, "Taking it back" and the
// post-start check `pauses`): the Lab's rescue module on its fake Runtime and fake check-config,
// the Runtime running `neutral.a` and `neutral.b`. A file "refused as a whole" is one whose
// check-config report gives, in composer mode, the problem `policy_catalog_compile_failed` naming
// no game (`count` 3) caused by `catalog_too_large` with its two numbers; the check-config of the
// root's live file (`actingd.config.json`) answers a report of its own where a test sets one.
// - catalog_preflight_515_r1: the live file's composition is not refused (no problem): such a file
//   ends `config replace` and `instance add` (its restart path) `config_refused_by_target`, whose
//   one direct cause is that refusal, with its count, its one direct cause and its numbers; the
//   live file's check-config ran once each; nothing is paused, closed or started, no pause is left,
//   the live configuration is as it was and the added instance is not registered.
// - catalog_preflight_515_r2: a file whose check-config reports no refusal as a whole goes
//   through, the running Runtime's own composition not being judged: no problem at all, a problem
//   of a game's own file (it names its game), and a problem naming no game in catalog mode (no
//   workbench composes there); each `config replace` swaps the file in, closes and starts the
//   Runtime and ends done.
// - catalog_preflight_515_r3: the live file's composition refused as a whole too, a file refused as
//   a whole that binds the same instances (a policy value changed) goes through: the live file's
//   check-config ran once, the Runtime was closed and started, the file swapped in, done.
// - catalog_preflight_515_r4: the live file's composition refused as a whole too, a file refused as
//   a whole without `neutral.b` goes through the same way (the restarted Runtime no longer has it).
// - catalog_preflight_515_r5: the live file's composition refused as a whole too, a file refused as
//   a whole that binds one instance more ends `config replace` (an instance written into the file)
//   and `instance add` (its restart path) as in r1, the live file's check-config ran once each,
//   nothing changed and neither added instance is registered.
// - catalog_preflight_515_p1: `config replace` of a file without `neutral.b`, which another party
//   holds paused: the restarted Runtime no longer has it, and the post-start check `pauses` does
//   not expect its pause (nor the hold's) any more: the row passes, the command ends done and the
//   hold is handed back.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files, and every key is made up.

use super::fixture::{FakeHost, word};
use super::gate_421_inst5::{self, ADDED};
use super::gate_479_inst_h::rescue_line;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
/// The alias a file of `config replace` binds beside `neutral.a` and `neutral.b` (r5).
const MORE: &str = "neutral.more";

/// The configuration document of `root`.
fn config_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join(CONFIG)).expect("the configuration")).expect("JSON")
}

/// A candidate of the configuration of `root`: its document in other bytes (compact JSON), with
/// `edit` applied.
fn candidate_of(base: &Path, root: &Path, edit: impl FnOnce(&mut Value)) -> PathBuf {
    let candidate = base.join("candidate.json");
    let mut document = config_of(root);
    edit(&mut document);
    fs::write(&candidate, serde_json::to_vec(&document).expect("JSON")).expect("the candidate");
    candidate
}

/// The composition refused as a whole as check-config gives it, in its report and as its note:
/// one problem naming no game, `policy_catalog_compile_failed` (`count` the instances composed)
/// caused by `catalog_too_large` with the bytes the catalog holds and the bound.
fn refused_whole() -> Value {
    json!({
        "code": "policy_catalog_compile_failed",
        "category": "error",
        "values": {"count": 3, "operation": "standard_pack_read"},
        "causes": [{
            "code": "catalog_too_large",
            "category": "error",
            "relation": "caused_by",
            "values": {"actual_bytes": 16_777_300, "limit_bytes": 16_777_216},
        }],
    })
}

/// A problem of a game's own `schedule.json`, naming the game.
fn game_problem() -> Value {
    json!({
        "code": "standard_pack_root_invalid",
        "category": "error",
        "values": {"operation": "standard_pack_read", "game": "neutral-game"},
    })
}

/// check-config's report member `standard_pack_schedule`: `problems`, nothing composed.
fn schedule_report(composer_mode: bool, problems: &[Value]) -> Value {
    json!({
        "composer_mode": composer_mode,
        "games": [],
        "rules": 0,
        "pools": 0,
        "profiles": 0,
        "events": 0,
        "unclassified": 0,
        "problems": problems,
        "left_out": [],
    })
}

/// Every check-config that passes reports `report` as its `standard_pack_schedule`, but one of the
/// root's live file, which reports `live`.
fn reports(host: &FakeHost, report: Value, live: Value) {
    host.programs
        .check_config_report
        .borrow_mut()
        .insert("standard_pack_schedule", report);
    host.programs
        .check_config_report_for
        .borrow_mut()
        .insert(CONFIG.to_owned(), json!({"standard_pack_schedule": live}));
}

/// The link of `outcome` (or of its causes, at any depth) for which `matches` holds.
fn link_where<'a>(outcome: &'a Value, matches: &dyn Fn(&Value) -> bool) -> Option<&'a Value> {
    if matches(outcome) {
        return Some(outcome);
    }
    outcome["causes"]
        .as_array()?
        .iter()
        .find_map(|link| link_where(link, matches))
}

/// The direct links of `outcome` of the relation `relation`, in order.
fn links<'a>(outcome: &'a Value, relation: &str) -> Vec<&'a Value> {
    outcome["causes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|link| link["relation"] == relation)
        .collect()
}

/// Whether any of `calls` paused, closed or started the Runtime.
fn held_or_restarted(calls: &[String]) -> bool {
    calls.iter().any(|call| {
        call.starts_with("pause ")
            || call.starts_with("global")
            || call == "shutdown"
            || call.starts_with("spawn")
    })
}

/// How many check-configs of the root's live file the host ran since its log held `logged` lines.
fn live_checks(host: &FakeHost, logged: usize) -> usize {
    let live = format!("{CONFIG} --install-root ");
    host.log.borrow()[logged..]
        .iter()
        .filter(|line| line.contains(" check-config --config ") && line.contains(live.as_str()))
        .count()
}

/// Whether the fake Runtime registers `alias`.
fn registered(host: &FakeHost, alias: &str) -> bool {
    host.runtime
        .instances
        .borrow()
        .iter()
        .any(|instance| instance.alias == alias)
}

/// A command refused for its file's composition refused as a whole: a non-zero exit;
/// `config_refused_by_target` whose one direct cause is `policy_catalog_compile_failed` naming no
/// game with `count` 3, whose one direct cause is `catalog_too_large` with its two numbers.
#[track_caller]
fn assert_refused_whole(name: &str, (line, exit): (Value, u8)) {
    assert_ne!(exit, 0, "{name}: {line}");
    let target = link_where(&line["outcome"], &|link| {
        link["values"]["install_refusal"] == "config_refused_by_target"
    })
    .unwrap_or_else(|| panic!("{name}: config_refused_by_target: {line}"));
    let direct = links(target, "caused_by");
    assert_eq!(direct.len(), 1, "{name}: {target}");
    let whole = direct[0];
    assert_eq!(
        whole["code"], "policy_catalog_compile_failed",
        "{name}: {whole}"
    );
    assert_eq!(whole["values"]["count"], json!(3), "{name}: {whole}");
    assert!(whole["values"].get("game").is_none(), "{name}: {whole}");
    let size = links(whole, "caused_by");
    assert_eq!(size.len(), 1, "{name}: {whole}");
    assert_eq!(size[0]["code"], "catalog_too_large", "{name}: {whole}");
    assert_eq!(
        size[0]["values"],
        json!({"actual_bytes": 16_777_300, "limit_bytes": 16_777_216}),
        "{name}: {whole}"
    );
}

/// Nothing paused, closed or started since the Runtime had been asked `calls_before` calls: it
/// runs, `neutral.a` and `neutral.b` hold no pause, there is no global pause, and the live file of
/// `root` holds `config`.
#[track_caller]
fn assert_unchanged(host: &FakeHost, root: &Path, name: &str, calls_before: usize, config: &[u8]) {
    let asked = host.runtime.calls.borrow()[calls_before..].to_vec();
    assert!(!held_or_restarted(&asked), "{name}: {asked:?}");
    assert!(host.runtime.running.get(), "{name}: the Runtime runs");
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{name}: {alias}");
    }
    assert!(host.runtime.global_pause.borrow().is_none(), "{name}");
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        config,
        "{name}"
    );
}

/// `config replace` of `candidate` on `root` went through: done, the live file's check-config ran
/// once, the Runtime was closed and started again, and the file is swapped in.
#[track_caller]
fn assert_replace_goes_through(host: &FakeHost, root: &Path, name: &str, candidate: &Path) {
    let content = fs::read(candidate).expect("the candidate's bytes");
    let calls_before = host.runtime.calls.borrow().len();
    let logged = host.log.borrow().len();
    let (line, exit) = rescue_line(
        host,
        root,
        "config replace",
        json!({"file": word(candidate)}),
    );
    assert_eq!(exit, 0, "{name}: {line}");
    assert_eq!(
        line["outcome"]["code"], "install_command_done",
        "{name}: {line}"
    );
    assert_eq!(live_checks(host, logged), 1, "{name}");
    let asked = host.runtime.calls.borrow()[calls_before..].to_vec();
    assert!(
        asked.iter().any(|call| call == "shutdown"),
        "{name}: {asked:?}"
    );
    assert!(
        asked.iter().any(|call| call.starts_with("spawn")),
        "{name}: {asked:?}"
    );
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        content,
        "{name}"
    );
}

/// The post-start check row `id` the operation `operation_id` of `root` recorded in its journal
/// (`null` when there is none).
fn post_check_row(root: &Path, operation_id: &str, id: &str) -> Value {
    let journal: Value = serde_json::from_slice(
        &fs::read(
            root.join("install")
                .join("operations")
                .join(format!("{operation_id}.json")),
        )
        .expect("the journal"),
    )
    .expect("journal JSON");
    journal["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|step| step["kind"] == "post_check")
        .and_then(|step| step["evidence"]["checks"].as_array())
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn catalog_preflight_515_r1_a_file_whose_composition_is_refused_as_a_whole_is_refused_first() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "refused", &host);
    let mut note = refused_whole();
    note["relation"] = json!("note");
    host.programs.check_config_notes.borrow_mut().push(note);
    // The file refused as a whole; the live file's composition is not.
    reports(
        &host,
        schedule_report(true, &[refused_whole()]),
        schedule_report(true, &[]),
    );
    let candidate = candidate_of(temp.path(), &root, |_| {});

    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    let calls_before = host.runtime.calls.borrow().len();
    let logged = host.log.borrow().len();
    assert_refused_whole(
        "config replace",
        rescue_line(
            &host,
            &root,
            "config replace",
            json!({"file": word(&candidate)}),
        ),
    );
    assert_eq!(live_checks(&host, logged), 1, "config replace");
    assert_unchanged(&host, &root, "config replace", calls_before, &config);

    let calls_before = host.runtime.calls.borrow().len();
    let logged = host.log.borrow().len();
    assert_refused_whole("instance add", gate_421_inst5::add(&host, &root, ADDED, 2));
    assert_eq!(live_checks(&host, logged), 1, "instance add");
    assert_unchanged(&host, &root, "instance add", calls_before, &config);
    assert!(
        !registered(&host, ADDED),
        "the added instance is not registered"
    );
}

#[test]
fn catalog_preflight_515_r2_a_file_without_a_refusal_as_a_whole_goes_through() {
    let temp = TempDir::new().expect("tempdir");
    let cases = [
        ("none", schedule_report(true, &[])),
        ("game", schedule_report(true, &[game_problem()])),
        ("catalog-mode", schedule_report(false, &[refused_whole()])),
    ];
    for (name, report) in cases {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = gate_421_inst5::running(temp.path(), name, &host);
        // The restart registers no instance the configuration does not name.
        host.runtime.registers_at_start.borrow_mut().clear();
        host.programs
            .check_config_report
            .borrow_mut()
            .insert("standard_pack_schedule", report);
        let candidate = temp.path().join(format!("{name}-candidate.json"));
        fs::write(
            &candidate,
            serde_json::to_vec(&config_of(&root)).expect("JSON"),
        )
        .expect("the candidate");
        let content = fs::read(&candidate).expect("the candidate's bytes");
        let calls_before = host.runtime.calls.borrow().len();

        let (line, exit) = rescue_line(
            &host,
            &root,
            "config replace",
            json!({"file": word(&candidate)}),
        );
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(
            line["outcome"]["code"], "install_command_done",
            "{name}: {line}"
        );
        let asked = host.runtime.calls.borrow()[calls_before..].to_vec();
        assert!(
            asked.iter().any(|call| call == "shutdown"),
            "{name}: {asked:?}"
        );
        assert!(
            asked.iter().any(|call| call.starts_with("spawn")),
            "{name}: {asked:?}"
        );
        assert_eq!(
            fs::read(root.join(CONFIG)).expect("the configuration"),
            content,
            "{name}"
        );
    }
}

#[test]
fn catalog_preflight_515_r3_a_file_binding_the_same_instances_goes_through_a_refused_live_one() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "same", &host);
    // The restart registers no instance the configuration does not name.
    host.runtime.registers_at_start.borrow_mut().clear();
    reports(
        &host,
        schedule_report(true, &[refused_whole()]),
        schedule_report(true, &[refused_whole()]),
    );
    let candidate = candidate_of(temp.path(), &root, |document| {
        document["policy"]["facts"]["fact_snapshot_id"] = json!("neutral-changed");
    });

    assert_replace_goes_through(&host, &root, "the same instances", &candidate);
    assert!(registered(&host, "neutral.a") && registered(&host, "neutral.b"));
}

#[test]
fn catalog_preflight_515_r4_a_file_binding_fewer_instances_goes_through_a_refused_live_one() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "fewer", &host);
    host.runtime.registers_at_start.borrow_mut().clear();
    // The restarted Runtime no longer has `neutral.b`.
    host.runtime
        .drops_at_start
        .borrow_mut()
        .push("neutral.b".to_owned());
    reports(
        &host,
        schedule_report(true, &[refused_whole()]),
        schedule_report(true, &[refused_whole()]),
    );
    let candidate = candidate_of(temp.path(), &root, |document| {
        for pointer in ["/instances", "/policy/facts/instances"] {
            if let Some(Value::Array(items)) = document.pointer_mut(pointer) {
                items.retain(|item| {
                    item["alias"] != "neutral.b" && item["instance_id"] != "neutral.b"
                });
            }
        }
    });

    assert_replace_goes_through(&host, &root, "fewer instances", &candidate);
    assert!(!registered(&host, "neutral.b"), "neutral.b is gone");
}

#[test]
fn catalog_preflight_515_r5_a_file_binding_one_more_instance_is_refused_with_a_refused_live_one() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "more", &host);
    reports(
        &host,
        schedule_report(true, &[refused_whole()]),
        schedule_report(true, &[refused_whole()]),
    );
    // `neutral.b`'s entry and row copied as [`MORE`]'s, the entry with an id of its own.
    let candidate = candidate_of(temp.path(), &root, |document| {
        for (pointer, member) in [
            ("/instances", "alias"),
            ("/policy/facts/instances", "instance_id"),
        ] {
            if let Some(Value::Array(items)) = document.pointer_mut(pointer)
                && let Some(mut copy) = items.last().cloned()
            {
                copy[member] = json!(MORE);
                if member == "alias" {
                    copy["instance_id"] = json!("instance_0000000000000000000000000000000c");
                    copy["instance_index"] = json!(2);
                }
                items.push(copy);
            }
        }
    });

    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    let calls_before = host.runtime.calls.borrow().len();
    let logged = host.log.borrow().len();
    assert_refused_whole(
        "config replace",
        rescue_line(
            &host,
            &root,
            "config replace",
            json!({"file": word(&candidate)}),
        ),
    );
    assert_eq!(live_checks(&host, logged), 1, "config replace");
    assert_unchanged(&host, &root, "config replace", calls_before, &config);
    assert!(!registered(&host, MORE), "the instance the file adds");

    let calls_before = host.runtime.calls.borrow().len();
    let logged = host.log.borrow().len();
    assert_refused_whole("instance add", gate_421_inst5::add(&host, &root, ADDED, 2));
    assert_eq!(live_checks(&host, logged), 1, "instance add");
    assert_unchanged(&host, &root, "instance add", calls_before, &config);
    assert!(
        !registered(&host, ADDED),
        "the added instance is not registered"
    );
}

#[test]
fn catalog_preflight_515_p1_a_removed_instances_pause_is_not_expected_after_the_restart() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "removed", &host);
    host.runtime.registers_at_start.borrow_mut().clear();
    host.runtime.pause_as("neutral.b", "other-party");
    // The restarted Runtime no longer has `neutral.b`, with its pauses.
    host.runtime
        .drops_at_start
        .borrow_mut()
        .push("neutral.b".to_owned());
    let candidate = candidate_of(temp.path(), &root, |document| {
        for pointer in ["/instances", "/policy/facts/instances"] {
            if let Some(Value::Array(items)) = document.pointer_mut(pointer) {
                items.retain(|item| {
                    item["alias"] != "neutral.b" && item["instance_id"] != "neutral.b"
                });
            }
        }
    });
    let content = fs::read(&candidate).expect("the candidate's bytes");

    let (line, exit) = rescue_line(
        &host,
        &root,
        "config replace",
        json!({"file": word(&candidate)}),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    let operation_id = line["outcome"]["values"]["install_operation_id"]
        .as_str()
        .expect("the operation")
        .to_owned();
    let pauses = post_check_row(&root, &operation_id, "pauses");
    assert_eq!(pauses["result"], "pass", "{pauses}");
    assert!(
        pauses["values"]["expected"].get("neutral.b").is_none(),
        "{pauses}"
    );
    // The file swapped in; the hold handed back, nothing left paused.
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        content
    );
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert!(
        host.runtime
            .instances
            .borrow()
            .iter()
            .all(|instance| instance.alias != "neutral.b"),
        "neutral.b is gone"
    );
    assert!(host.runtime.global_pause.borrow().is_none());
}
