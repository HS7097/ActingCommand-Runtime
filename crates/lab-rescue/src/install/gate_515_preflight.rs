// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CONFIG-PREFLIGHT (contracts/install-cli.md, the Lab's rescue module's `config
// replace` and `config restore`; "What device drives an instance", the run-time instructions):
// with a Runtime running, `config replace` and `config restore` hand its instructions to the live
// build's check-config with the file they put in place, in their hold's pause step, before the
// close, as `instance add` and `instance device` do.
// - preflight_515_l1: a check-config that refuses the configuration in effect over them (a start
//   could not record it: `runtime_fact_record_list_too_large` with `fact_key`, `count`,
//   `limit_count`) ends each command `config_refused_by_target` with that refusal as its cause; the
//   instructions went to it whole; the Runtime was paused and never closed or started, every pause
//   was handed back, and the live configuration is as it was.
// Fix round 1 (the review of #2220, its point to change): their part is copied only after the
// close, so check-config is handed the file the command checked; the fake check-config refuses a
// `--config` that names no file as the real one does (`config_unavailable`, stage `config_load`).
// - preflight_515_l2: with a Runtime that holds an instruction and a check-config that passes,
//   `config replace` and then `config restore` each go through: check-config is handed the
//   instruction with the file the command checked (never its part), the file is swapped in, the
//   Runtime is closed and started again, its post-start checks pass (the instruction restored) and
//   every pause is handed back.
// - preflight_515_l3: a candidate another hand rewrote after the command read its SHA-256 (while
//   the command's own check-config of it ran, before the operation opened, which records that
//   SHA-256 for its stage step) is refused `build_invalid` naming it in the pause step, before
//   check-config is handed the instruction; nothing is closed or swapped and every pause is handed
//   back.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files, and every key is made up.

use super::fixture::{FakeHost, OnceHook, word};
use super::gate_421_inst5;
use super::gate_479_inst_h::rescue_line;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
/// The instruction the running Runtime holds.
const INSTRUCTION: &str = "instance.instance_00000000000000000000000000000515.extra_0";
/// The fact check-config names in its refusal.
const FACT_KEY: &str = "config.parameters.instance.instance_00000000000000000000000000000515";

/// A candidate of the configuration of `root`: its document in other bytes (compact JSON).
fn candidate_of(base: &Path, root: &Path) -> PathBuf {
    let candidate = base.join("candidate.json");
    let document: Value =
        serde_json::from_slice(&fs::read(root.join(CONFIG)).expect("the configuration"))
            .expect("JSON");
    fs::write(&candidate, serde_json::to_vec(&document).expect("JSON")).expect("the candidate");
    candidate
}

/// The refusal check-config prints for a configuration in effect over the instructions that a
/// start could not record: one instance's fact one row past its bound.
fn refusal() -> Value {
    json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "runtime_fact_record_list_too_large",
        "category": "error",
        "values": {
            "stage": "config_validate",
            "fact_key": FACT_KEY,
            "count": 257,
            "limit_count": 256
        }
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

#[test]
fn preflight_515_l1_config_replace_and_restore_refuse_what_a_start_could_not_record() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "preflight", &host);
    // The restart of the replace below registers no instance the configuration does not name.
    host.runtime.registers_at_start.borrow_mut().clear();
    let candidate = candidate_of(temp.path(), &root);

    // A refused command: the cause named, the instructions handed over, nothing closed or changed,
    // no pause left.
    let refused = |name: &str, params: Value| {
        *host.runtime.instructions.borrow_mut() = vec![(INSTRUCTION.to_owned(), "true".to_owned())];
        host.programs.instructions_refusal.replace(Some(refusal()));
        let config = fs::read(root.join(CONFIG)).expect("the configuration");
        let calls_before = host.runtime.calls.borrow().len();
        let handed_before = host.programs.instruction_files.borrow().len();

        let (line, exit) = rescue_line(&host, &root, name, params);
        assert_ne!(exit, 0, "{name}: {line}");
        let target = link_where(&line["outcome"], &|link| {
            link["values"]["install_refusal"] == "config_refused_by_target"
        })
        .unwrap_or_else(|| panic!("{name}: config_refused_by_target: {line}"));
        let cause = link_where(target, &|link| {
            link["code"] == "runtime_fact_record_list_too_large"
        })
        .unwrap_or_else(|| panic!("{name}: the record's refusal: {line}"));
        assert_eq!(cause["values"]["fact_key"], json!(FACT_KEY), "{name}");
        assert_eq!(cause["values"]["count"], json!(257), "{name}");
        assert_eq!(cause["values"]["limit_count"], json!(256), "{name}");
        // The rows went to check-config whole, with the file.
        let handed = host.programs.instruction_files.borrow();
        assert_eq!(handed.len(), handed_before + 1, "{name}");
        let (_, content) = handed.last().expect("check-config read the instructions");
        assert_eq!(
            content["rows"][0]["config_key"]["value"],
            json!(INSTRUCTION),
            "{name}: {content}"
        );
        // Paused and handed back, never closed or started; the live file as it was.
        let asked = host.runtime.calls.borrow()[calls_before..].to_vec();
        assert!(
            asked.iter().any(|call| call.starts_with("pause ")),
            "{name}: {asked:?}"
        );
        assert!(
            !asked
                .iter()
                .any(|call| call == "shutdown" || call.starts_with("spawn")),
            "{name}: {asked:?}"
        );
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
        // The next command starts clean.
        host.programs.instructions_refusal.replace(None);
        host.runtime.instructions.borrow_mut().clear();
    };

    refused("config replace", json!({"file": word(&candidate)}));

    // A replace without instructions goes through; the file it kept is the one to restore.
    let (replaced, exit) = rescue_line(
        &host,
        &root,
        "config replace",
        json!({"file": word(&candidate)}),
    );
    assert_eq!(exit, 0, "{replaced}");
    let backup = replaced["backup"].as_str().expect("the backup").to_owned();

    refused("config restore", json!({"backup": backup}));
}

/// Fix round 1: the `result` of the post-start check `id` that the operation `operation_id` of
/// `root` recorded in its journal (`null` when there is none).
fn post_check(root: &Path, operation_id: &str, id: &str) -> Value {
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
        .map_or(Value::Null, |row| row["result"].clone())
}

#[test]
fn preflight_515_l2_config_replace_and_restore_go_through_over_an_instruction() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "through", &host);
    // The restarts below register no instance the configuration does not name.
    host.runtime.registers_at_start.borrow_mut().clear();
    *host.runtime.instructions.borrow_mut() = vec![(INSTRUCTION.to_owned(), "true".to_owned())];
    let candidate = candidate_of(temp.path(), &root);

    // A command that goes through over the instruction, putting `file` in place: its answer.
    let through = |name: &str, params: Value, file: &Path| -> Value {
        let content = fs::read(file).expect("the file put in place");
        let calls_before = host.runtime.calls.borrow().len();
        let handed_before = host.programs.instruction_files.borrow().len();
        let log_before = host.log.borrow().len();

        let (line, exit) = rescue_line(&host, &root, name, params);
        assert_eq!(exit, 0, "{name}: {line}");
        // The instruction went to check-config whole, with the file the command checked and not
        // its part, which the stage step copies only after the close.
        {
            let handed = host.programs.instruction_files.borrow();
            assert_eq!(handed.len(), handed_before + 1, "{name}");
            let (_, read) = handed.last().expect("check-config read the instructions");
            assert_eq!(
                read["rows"][0]["config_key"]["value"],
                json!(INSTRUCTION),
                "{name}: {read}"
            );
        }
        let file_name = file
            .file_name()
            .map(|file_name| file_name.to_string_lossy().into_owned())
            .expect("the file's name");
        let ran = host.log.borrow()[log_before..]
            .iter()
            .filter(|ran| ran.contains("check-config") && ran.contains("--instructions"))
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(ran.len(), 1, "{name}: {ran:?}");
        assert!(ran[0].contains(&file_name), "{name}: {ran:?}");
        assert!(
            !ran[0].contains(&format!("{CONFIG}.new-")),
            "{name}: {ran:?}"
        );
        // Swapped in, closed and started again, checked with the instruction restored, every
        // pause handed back.
        assert_eq!(
            fs::read(root.join(CONFIG)).expect("the configuration"),
            content,
            "{name}"
        );
        let asked = host.runtime.calls.borrow()[calls_before..].to_vec();
        assert!(
            asked.iter().any(|call| call.starts_with("pause ")),
            "{name}: {asked:?}"
        );
        assert!(
            asked.iter().any(|call| call == "shutdown"),
            "{name}: {asked:?}"
        );
        assert!(
            asked.iter().any(|call| call.starts_with("spawn")),
            "{name}: {asked:?}"
        );
        assert!(host.runtime.running.get(), "{name}: the Runtime runs");
        let operation_id = line["outcome"]["values"]["install_operation_id"]
            .as_str()
            .expect("the operation")
            .to_owned();
        assert_eq!(
            post_check(&root, &operation_id, "instructions"),
            json!("pass"),
            "{name}"
        );
        for alias in ["neutral.a", "neutral.b"] {
            assert_eq!(host.runtime.pause_of(alias), None, "{name}: {alias}");
        }
        assert!(host.runtime.global_pause.borrow().is_none(), "{name}");
        line
    };

    let replaced = through(
        "config replace",
        json!({"file": word(&candidate)}),
        &candidate,
    );
    let backup = replaced["backup"].as_str().expect("the backup").to_owned();
    through(
        "config restore",
        json!({"backup": backup.as_str()}),
        Path::new(&backup),
    );
}

#[test]
fn preflight_515_l3_a_candidate_rewritten_since_it_was_read_is_refused_before_check_config() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "rewritten", &host);
    host.runtime.registers_at_start.borrow_mut().clear();
    *host.runtime.instructions.borrow_mut() = vec![(INSTRUCTION.to_owned(), "true".to_owned())];
    let candidate = candidate_of(temp.path(), &root);
    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    // Another hand rewrites the candidate while the command's own check-config of it runs: after
    // the command read its SHA-256, which the operation records for its stage step.
    let rewrite: OnceHook = {
        let candidate = candidate.clone();
        Box::new(move || {
            let mut bytes = fs::read(&candidate).expect("the candidate");
            bytes.push(b'\n');
            fs::write(&candidate, bytes).expect("another hand's candidate");
        })
    };
    *host.programs.on_check_config.borrow_mut() = Some(rewrite);
    let calls_before = host.runtime.calls.borrow().len();

    let (line, exit) = rescue_line(
        &host,
        &root,
        "config replace",
        json!({"file": word(&candidate)}),
    );
    assert_ne!(exit, 0, "{line}");
    let changed = link_where(&line["outcome"], &|link| {
        link["values"]["install_refusal"] == "build_invalid"
    })
    .unwrap_or_else(|| panic!("build_invalid: {line}"));
    assert!(
        changed["values"]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("candidate.json")),
        "{changed}"
    );
    // check-config was never handed the instruction; paused and handed back, never closed or
    // started; the live file as it was.
    assert!(host.programs.instruction_files.borrow().is_empty());
    let asked = host.runtime.calls.borrow()[calls_before..].to_vec();
    assert!(
        asked.iter().any(|call| call.starts_with("pause ")),
        "{asked:?}"
    );
    assert!(
        !asked
            .iter()
            .any(|call| call == "shutdown" || call.starts_with("spawn")),
        "{asked:?}"
    );
    assert!(host.runtime.running.get(), "the Runtime runs");
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}");
    }
    assert!(host.runtime.global_pause.borrow().is_none());
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        config
    );
}
