// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 (since 0.12.205; contracts/runtime-watchdog.md, "Observation" item 5, U): the
// installer's changes of a handset's binding and of a hot-only instance outlive the Runtime they
// asked. With every file in place and only the answer owed, or a success recorded and only the end
// owed, the next tick starts a Runtime on them and names the operation; in every other state of the
// same journals it stands aside as before.
//
// Whole `run-once --from-task` ticks over the crashed root of `gate_382_a4` on its fake machine. The
// journals are the members the watchdog reads, as the Lab's `instance_binding` and `instance_hot`
// write them; that what they really write is read so is asserted beside them (crates/lab-rescue,
// `swap_t12`, `b12_t12`, `b13b_t22`).

use super::gate_382_a4::{Behaviour, FakeMachine, describe, install_root, tick};
use super::install_state::{awaits_only_its_answer, owes_only_its_end, unfinished_operation};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const OP: &str = "op-1700000000000";
const STARTED_LINE: &str = " WARN watchdog_started_runtime ";

// An unfinished `config_replace` with `inputs` and the steps `steps`, each its kind and state.
fn journal(inputs: &Value, steps: &[(&str, &str)]) -> Value {
    let steps = steps
        .iter()
        .enumerate()
        .map(|(index, (kind, state))| {
            json!({"n": index + 1, "kind": kind, "target": "neutral", "intent": {},
                "state": state, "evidence": null})
        })
        .collect::<Vec<_>>();
    json!({
        "schema_version": "actingcommand.install-operation.v1",
        "operation_id": OP,
        "kind": "config_replace",
        "inputs": inputs,
        "steps": steps,
        "undo": null,
        "result": null,
        "finished_at_unix_ms": null,
    })
}

// A binding change sent and not answered: of one instance, or of a group.
fn binding(group: bool) -> Value {
    let (input, apply) = if group {
        ("instance_group_binding", "apply_group_binding")
    } else {
        ("instance_binding", "apply_binding")
    };
    journal(
        &json!({ input: {"request_id": "neutral"} }),
        &[("swap_file", "done"), (apply, "started")],
    )
}

// The record of a binding's apply once the Lab saw its connection fail.
fn lost() -> Value {
    json!({"receipt": null, "ledger": null, "first_error": {"code": "neutral"},
        "returning": false, "verified": false, "not_submitted": false})
}

// A hot-only addition or removal sent and not answered.
fn hot(input: &str) -> Value {
    let mut journal = journal(
        &json!({ input: {"alias": "neutral.a", "hot_only": true} }),
        &[
            ("guard_instance", "done"),
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "started"),
        ],
    );
    journal["steps"][0]["evidence"] = json!({
        "pause": null,
        "apply": {"request_id": "neutral", "correlation_id": "neutral", "reply": null},
        "hand_back": null,
        "returning": false,
        "first_error": null,
    });
    journal
}

// The root with `journal` as its one unfinished operation.
fn unfinished(root: &Path, journal: &Value) {
    let install = root.join("install");
    fs::create_dir_all(install.join("operations")).expect("the operations folder");
    fs::write(
        install.join("operations").join(format!("{OP}.json")),
        journal.to_string(),
    )
    .expect("the journal");
    let current = json!({"operation_id": OP, "kind": "config_replace",
        "started_at_unix_ms": 1_700_000_000_000_u64});
    fs::write(install.join("current.json"), current.to_string()).expect("current.json");
}

// What the record holds of an apply that succeeded, or was refused: a receipt or the ledger's terminal.
fn proof(succeeded: bool) -> Value {
    let rejected = if succeeded {
        Value::Null
    } else {
        json!({"code": "neutral"})
    };
    json!({"terminal": {"sequence": 12, "event_id": "neutral"}, "rejected": rejected})
}

// Goes red when a change whose files are all in place keeps the Runtime down until somebody resumes
// it, its answer missing or a recorded success whose end was not written; when the start does not say
// which operation is still to be settled; when the operation no longer stands in the way of whoever
// else asks; and when the manual start, which would stop a Runtime that may still be answering, is told
// that one without an answer owes only its end, or is not told so of one with a success.
#[test]
fn unsettled_t1_a_change_that_owes_only_its_answer_is_started_beside_and_named() {
    let mut after_an_error = binding(false);
    after_an_error["steps"][1]["evidence"] = lost();
    let mut cases = vec![
        ("binding".to_owned(), false, binding(false)),
        (
            "binding whose connection failed".to_owned(),
            false,
            after_an_error,
        ),
        ("group binding".to_owned(), false, binding(true)),
        ("addition".to_owned(), false, hot("instance_add")),
        ("removal".to_owned(), false, hot("instance_remove")),
    ];
    for group in [false, true] {
        for member in ["receipt", "ledger"] {
            let mut journal = binding(group);
            journal["steps"][1]["evidence"] = lost();
            journal["steps"][1]["evidence"][member] = proof(true);
            cases.push((
                format!("binding, group {group}, a success as {member}"),
                true,
                journal,
            ));
        }
    }
    for input in ["instance_add", "instance_remove"] {
        let mut journal = hot(input);
        journal["steps"][0]["evidence"]["apply"]["reply"] = json!({"applied": {}});
        cases.push((format!("{input}, answered with a success"), true, journal));
        let mut journal = hot(input);
        journal["steps"][0]["evidence"]["ledger"] = proof(true);
        cases.push((format!("{input}, a success in the ledger"), true, journal));
    }
    for (case, succeeded, journal) in cases {
        let base = TempDir::new().expect("tempdir");
        let root = install_root(base.path());
        unfinished(&root, &journal);
        let machine = FakeMachine::new(Behaviour::AnswersAt { poll: 1 });

        let (report, _) = tick(&root, &machine);

        assert_eq!(
            report.outcome.code().as_str(),
            "watchdog_started_runtime",
            "{case}: {}",
            describe(&report)
        );
        assert_eq!(machine.spawned(), 1, "{case}");
        assert_eq!(
            report.data.get("unsettled_operation"),
            Some(&json!({"operation_id": OP, "next": {"resume": ["op", "resume", OP]}})),
            "{case}: {}",
            describe(&report)
        );
        let log = fs::read_to_string(root.join("watchdog").join("watchdog.log")).expect("the log");
        let started = log
            .lines()
            .filter(|line| line.contains(STARTED_LINE))
            .collect::<Vec<_>>();
        assert_eq!(started.len(), 1, "{case}: {log}");
        assert!(
            started[0].contains(&format!(" unsettled_operation={OP} ")),
            "{case}: {log}"
        );
        assert_eq!(
            unfinished_operation(&root),
            Some(Some(OP.to_owned())),
            "{case}: nothing settled it"
        );
        assert_eq!(owes_only_its_end(&root, OP), succeeded, "{case}");
        assert_eq!(awaits_only_its_answer(&root, OP), !succeeded, "{case}");
    }

    // No such operation: neither the member nor the field.
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    let (report, _) = tick(&root, &FakeMachine::new(Behaviour::AnswersAt { poll: 1 }));
    assert!(report.data.get("unsettled_operation").is_none());
    let log = fs::read_to_string(root.join("watchdog").join("watchdog.log")).expect("the log");
    assert!(!log.contains("unsettled_operation"), "{log}");
}

// Goes red when a start is made on files of which only some are in place, on ones a return or an undo
// has begun to put back, a recorded success or not, for a refusal that came and was not acted on, or for
// any other operation.
#[test]
fn unsettled_t2_every_state_near_it_stands_aside_as_before() {
    let mut cases: Vec<(String, Value)> = Vec::new();
    for group in [false, true] {
        let mut add = |name: &str, change: &dyn Fn(&mut Value)| {
            let mut journal = binding(group);
            journal["steps"][1]["evidence"] = lost();
            change(&mut journal);
            cases.push((format!("binding, group {group}: {name}"), journal));
        };
        add("the swap under way", &|j| {
            j["steps"][0]["state"] = json!("started");
            j["steps"][1]["state"] = json!("planned");
        });
        add("not sent", &|j| j["steps"][1]["state"] = json!("planned"));
        add("closed", &|j| j["steps"][1]["state"] = json!("done"));
        add("put back", &|j| j["steps"][0]["state"] = json!("undone"));
        for member in ["returning", "verified", "not_submitted"] {
            add(member, &|j| {
                j["steps"][1]["evidence"][member] = json!(true);
            });
        }
        for member in ["receipt", "ledger"] {
            add(&format!("a refusal as {member}"), &|j| {
                j["steps"][1]["evidence"][member] = proof(false);
            });
        }
        add("a receipt and a ledger that disagree", &|j| {
            j["steps"][1]["evidence"]["receipt"] = proof(true);
            j["steps"][1]["evidence"]["ledger"] = proof(false);
        });
        add("a success, returning", &|j| {
            j["steps"][1]["evidence"]["receipt"] = proof(true);
            j["steps"][1]["evidence"]["returning"] = json!(true);
        });
        add("an evidence of another shape", &|j| {
            j["steps"][1]["evidence"] = json!({"first_error": null});
        });
        add("no record of the request", &|j| j["inputs"] = json!({}));
        let other = binding(!group)["inputs"].clone();
        add("the other input", &|j| j["inputs"] = other.clone());
        add("an ordinary apply", &|j| {
            j["steps"][1]["kind"] = json!("apply_change");
        });
    }
    for input in ["instance_add", "instance_remove"] {
        let mut add = |name: &str, change: &dyn Fn(&mut Value)| {
            let mut journal = hot(input);
            change(&mut journal);
            cases.push((format!("{input}: {name}"), journal));
        };
        add("the swap under way", &|j| {
            j["steps"][2]["state"] = json!("started");
            j["steps"][3]["state"] = json!("planned");
        });
        add("not sent", &|j| {
            j["steps"][3]["state"] = json!("planned");
            j["steps"][0]["evidence"]["apply"] = Value::Null;
        });
        add("refused", &|j| {
            j["steps"][0]["evidence"]["apply"]["reply"] = json!({"denied": {}});
        });
        add("its refusal in the ledger", &|j| {
            j["steps"][0]["evidence"]["ledger"] = proof(false);
        });
        add("answered, returning", &|j| {
            j["steps"][0]["evidence"]["apply"]["reply"] = json!({"applied": {}});
            j["steps"][0]["evidence"]["returning"] = json!(true);
        });
        add("returning", &|j| {
            j["steps"][0]["evidence"]["returning"] = json!(true);
        });
        add("handing its pause back", &|j| {
            j["steps"][0]["evidence"]["hand_back"] = json!({"reply": null});
        });
        add("without the switch", &|j| {
            j["inputs"][input]["hot_only"] = Value::Null;
        });
        add("without its guard", &|j| {
            j["steps"].as_array_mut().expect("the steps").remove(0);
        });
    }
    for (name, member, value) in [
        ("undone", "undo", json!({"started_at_unix_ms": 1})),
        ("rolled back", "rollback", json!({"to": "neutral"})),
        ("ended", "finished_at_unix_ms", json!(1)),
        ("of another kind", "kind", json!("update")),
        ("of another id", "operation_id", json!("op-1")),
        ("of another schema", "schema_version", json!("neutral")),
    ] {
        for mut journal in [binding(false), binding(true), hot("instance_add")] {
            journal[member] = value.clone();
            cases.push((name.to_owned(), journal));
        }
    }

    for (case, journal) in cases {
        let base = TempDir::new().expect("tempdir");
        let root = install_root(base.path());
        unfinished(&root, &journal);
        let machine = FakeMachine::new(Behaviour::AnswersAt { poll: 1 });

        let (report, _) = tick(&root, &machine);

        assert_eq!(
            report.outcome.code().as_str(),
            "watchdog_installer_unfinished",
            "{case}: {}",
            describe(&report)
        );
        assert_eq!(
            report.outcome.value("install_operation_id"),
            Some(&json!(OP)),
            "{case}"
        );
        assert_eq!(machine.spawned(), 0, "{case}");
        assert!(report.data.get("unsettled_operation").is_none(), "{case}");
    }
}
