// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CATALOG-PREFLIGHT (the coordinator's work order of 12-17, items 2 and 4;
// contracts/install-cli.md, the composites, "Taking it back" and the post-start check `pauses`):
// the Lab's rescue module on its fake Runtime and fake check-config, the Runtime running
// `neutral.a` and `neutral.b`.
// - catalog_preflight_515_r1: a file whose check-config reports the composition of the scheduler
//   workbench's rules refused as a whole (in composer mode, a problem naming no game:
//   `policy_catalog_compile_failed` caused by `catalog_too_large` with its two numbers) ends
//   `config replace` and `instance add` (its restart path) `config_refused_by_target`, that refusal
//   with its cause and numbers as the cause: nothing is paused, closed or started, no pause is left,
//   the live configuration is as it was and the added instance is not registered.
// - catalog_preflight_515_r2: a file whose check-config reports no refusal as a whole goes
//   through, the running Runtime's own composition not being judged: no problem at all, a problem
//   of a game's own file (it names its game), and a problem naming no game in catalog mode (no
//   workbench composes there); each `config replace` swaps the file in, closes and starts the
//   Runtime and ends done.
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

/// Whether any of `calls` paused, closed or started the Runtime.
fn held_or_restarted(calls: &[String]) -> bool {
    calls.iter().any(|call| {
        call.starts_with("pause ")
            || call.starts_with("global")
            || call == "shutdown"
            || call.starts_with("spawn")
    })
}

/// The row `id` of the post-start check the operation `operation_id` of `root` recorded in its
/// journal (`null` when there is none).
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
    host.programs.check_config_report.borrow_mut().insert(
        "standard_pack_schedule",
        schedule_report(true, &[refused_whole()]),
    );
    let candidate = candidate_of(temp.path(), &root, |_| {});

    // A refused command: the refusal as a whole its cause, with its cause and numbers; nothing
    // paused, closed or started; no pause left; the live file as it was.
    let refused = |name: &str, (line, exit): (Value, u8)| {
        assert_ne!(exit, 0, "{name}: {line}");
        let target = link_where(&line["outcome"], &|link| {
            link["values"]["install_refusal"] == "config_refused_by_target"
        })
        .unwrap_or_else(|| panic!("{name}: config_refused_by_target: {line}"));
        let whole = link_where(target, &|link| {
            link["code"] == "policy_catalog_compile_failed"
        })
        .unwrap_or_else(|| panic!("{name}: the refusal as a whole: {line}"));
        assert_eq!(whole["values"]["count"], json!(3), "{name}: {whole}");
        assert!(whole["values"].get("game").is_none(), "{name}: {whole}");
        let cause = link_where(whole, &|link| link["code"] == "catalog_too_large")
            .unwrap_or_else(|| panic!("{name}: the size: {line}"));
        assert_eq!(
            cause["values"],
            json!({"actual_bytes": 16_777_300, "limit_bytes": 16_777_216}),
            "{name}: {cause}"
        );
    };
    let unchanged = |name: &str, calls_before: usize, config: &[u8]| {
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
    };

    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    let calls_before = host.runtime.calls.borrow().len();
    refused(
        "config replace",
        rescue_line(
            &host,
            &root,
            "config replace",
            json!({"file": word(&candidate)}),
        ),
    );
    unchanged("config replace", calls_before, &config);

    let calls_before = host.runtime.calls.borrow().len();
    refused("instance add", gate_421_inst5::add(&host, &root, ADDED, 2));
    unchanged("instance add", calls_before, &config);
    assert!(
        host.runtime
            .instances
            .borrow()
            .iter()
            .all(|instance| instance.alias != ADDED),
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
