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
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files, and every key is made up.

use super::fixture::{FakeHost, word};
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
