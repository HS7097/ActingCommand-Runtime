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
//
// And what the Lab asks of the owner journal and the start logs once no Runtime runs
// (`observe::starts_since`): whether another Runtime ran on those files since, or a start on them failed.

use super::gate_382_a4::{Behaviour, FakeMachine, describe, install_root, tick};
use super::install_state::{awaits_only_its_answer, owes_only_its_end, unfinished_operation};
use super::observe::{Starts, starts_since};
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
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

const ASKED: &str = "epoch-asked";
const LATER: &str = "epoch-later";
const OFFLINE: &str = "epoch-offline";
const FAILED: &str = "epoch-failed";
const FIRST_OPENED: u64 = 1_700_000_000_000;
const HOUR: u64 = 3_600_000;
const FIRST_PID: u64 = 10;

// How an owner went, by the records its guard leaves (contracts/owner-journal.md).
#[derive(Clone, Copy)]
enum Went {
    // A device used, closed in order.
    Served,
    // A device used, its process died.
    Died,
    // Opened and closed, nothing between: an offline command, or a start that used no device.
    Quiet,
    // Opened, and nothing after: the same, its process ended half way.
    Cut,
}

// What the owner's log says: an offline command has none, and neither has a start nobody logged.
#[derive(Clone, Copy)]
enum Logged {
    Ready,
    // It took the state root, and was not ready.
    Unready,
    // It was refused before it took the state root: the log of another start than the owner's.
    Refused,
    Nothing,
}

// An owner: its epoch, how it went and what its log says.
type Owner = (&'static str, Went, Logged);

// The records of `owners`, the first opened at FIRST_OPENED, each an hour after the one before it, by the
// next process id, and closed half an hour after it opened.
fn owner_records(owners: &[Owner]) -> Vec<Value> {
    let mut records: Vec<Value> = Vec::new();
    for (index, (epoch, went, _)) in (0_u64..).zip(owners) {
        let opened_at = FIRST_OPENED + index * HOUR;
        let record = |closed_at: Option<u64>, disposition: &str| {
            json!({
                "schema_version": "actingcommand.runtime-owner.v2",
                "revision": 1,
                "owner_epoch": epoch,
                "pid": FIRST_PID + index,
                "started_at_unix_ms": opened_at,
                "active": closed_at.is_none(),
                "active_instances": [],
                "closed_at_unix_ms": closed_at,
                "resource_disposition": disposition,
            })
        };
        let closed = record(Some(opened_at + HOUR / 2), "none");
        records.push(record(None, "none"));
        match went {
            Went::Served => {
                records.push(record(None, "in_use"));
                records.push(record(None, "confirmed_closed"));
                records.push(closed);
            }
            Went::Died => records.push(record(None, "in_use")),
            Went::Quiet => records.push(closed),
            Went::Cut => {}
        }
    }
    for (index, record) in records.iter_mut().enumerate() {
        record["revision"] = json!(index + 1);
    }
    records
}

// actingd's line of one outcome in its log.
fn daemon_line(code: &str, category: &str, values: &Value) -> String {
    let envelope = json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": code,
        "category": category,
        "values": values,
    });
    format!("OUTCOME actingd: {envelope}\n")
}

// The log of a start of the process `pid`, which ended: a ready line has more after it than the end of a
// log anybody reads back from.
fn start_log(pid: u64, logged: Logged) -> String {
    let mut log = String::new();
    if matches!(logged, Logged::Ready | Logged::Unready) {
        log.push_str("actingd vendor_output stdout=file stderr=file sink=open\n");
        log.push_str(&daemon_line("ledger_opened", "info", &json!({})));
    }
    if matches!(logged, Logged::Ready) {
        log.push_str(&daemon_line(
            "runtime_ready",
            "success",
            &json!({"pid": pid}),
        ));
        log.push_str(&"actingd neutral line\n".repeat(4_000));
    }
    log.push_str(&daemon_line("runtime_stopped", "info", &json!({})));
    log
}

// The logs `owners` leave, each with when it was last written: a quarter of an hour after its owner opened.
fn logs_of(owners: &[Owner]) -> Vec<(u64, String)> {
    (0_u64..)
        .zip(owners)
        .filter(|(_, (_, _, logged))| !matches!(logged, Logged::Nothing))
        .map(|(index, (_, _, logged))| {
            (
                FIRST_OPENED + index * HOUR + HOUR / 4,
                start_log(FIRST_PID + index, *logged),
            )
        })
        .collect()
}

// What `starts_since` says of ASKED by the owner journal of `records` and the start logs `logs`.
fn since(records: &[Value], logs: &[(u64, String)]) -> Result<Starts, Outcome> {
    let base = TempDir::new().expect("tempdir");
    let folder = base.path().join("watchdog");
    fs::create_dir_all(&folder).expect("the log folder");
    let text = records
        .iter()
        .map(|record| format!("{record}\n"))
        .collect::<String>();
    fs::write(base.path().join("owner.lock"), text).expect("the owner journal");
    for (index, (written_at, text)) in logs.iter().enumerate() {
        let path = folder.join(format!("actingd-{index}.log"));
        fs::write(&path, text).expect("a start's log");
        File::options()
            .write(true)
            .open(&path)
            .and_then(|log| log.set_modified(UNIX_EPOCH + Duration::from_millis(*written_at)))
            .expect("when the log was written");
    }
    starts_since(base.path(), &[folder], ASKED)
}

// Goes red when a Runtime that was ready after the asked one is not seen, so that the file it ran on is
// taken away: one that stopped in order, one whose process died, one that used no device, one that an
// offline command's epoch or a failed start follows, and one of a journal folded or begun anew since. And
// when what never ran is taken for one, so that a file no Runtime ran on stays: the asked owner's own
// records, the epoch `ledger-maintenance` and `claim-state-root` open, closed or cut off half way, a start
// that took the state root and failed before it was ready, and one nothing says was ready, its log gone or
// another process's. When such a start, which may have dropped a pause, is not told from no start at all:
// an offline command's epoch, or a start refused before it took the state root. A journal that does not
// read is a failure, never an answer.
#[test]
fn unsettled_t3_a_runtime_started_since_is_told_from_an_offline_commands_epoch() {
    use Logged::{Nothing, Ready, Refused, Unready};
    use Went::{Cut, Died, Quiet, Served};
    const DEAD: Owner = (ASKED, Died, Ready);
    const CUT: Owner = ("epoch-cut-off", Cut, Nothing);
    const STOPPED: Owner = (LATER, Served, Ready);
    const BROKEN: Owner = (FAILED, Served, Unready);
    let ready = [
        ("one that stopped", vec![DEAD, STOPPED]),
        (
            "one that died",
            vec![(ASKED, Served, Ready), (LATER, Died, Ready)],
        ),
        ("no device used", vec![DEAD, (LATER, Quiet, Ready)]),
        ("dead with no device used", vec![DEAD, (LATER, Cut, Ready)]),
        ("then the others", vec![DEAD, STOPPED, CUT, BROKEN]),
        ("offline first", vec![DEAD, CUT, (LATER, Died, Ready)]),
        ("a journal begun anew", vec![STOPPED]),
    ];
    let unready = [
        ("a start that failed", vec![DEAD, BROKEN]),
        ("that died", vec![DEAD, (FAILED, Died, Unready)]),
        ("no device used", vec![DEAD, (FAILED, Quiet, Unready)]),
        (
            "dead with no device used",
            vec![DEAD, (FAILED, Cut, Unready)],
        ),
        ("without a log", vec![DEAD, (LATER, Served, Nothing)]),
        ("then offline", vec![DEAD, BROKEN, CUT]),
        ("a journal begun anew", vec![BROKEN]),
    ];
    let none = [
        ("the asked one alone, dead", vec![DEAD]),
        ("the asked one alone, closed", vec![(ASKED, Served, Ready)]),
        ("one before it", vec![STOPPED, DEAD]),
        ("a failed one before it", vec![BROKEN, DEAD]),
        ("offline", vec![DEAD, (OFFLINE, Quiet, Nothing)]),
        ("offline, cut off", vec![DEAD, CUT]),
        (
            "offline, and a start refused",
            vec![DEAD, (OFFLINE, Cut, Refused)],
        ),
        ("a journal begun anew offline", vec![CUT]),
        ("nobody", Vec::new()),
    ];
    for (expected, cases) in [
        (Starts::Ready, ready.as_slice()),
        (Starts::Unready, unready.as_slice()),
        (Starts::None, none.as_slice()),
    ] {
        for (case, owners) in cases {
            let said = since(&owner_records(owners), &logs_of(owners));
            assert_eq!(said, Ok(expected), "{case}");
        }
    }

    // The ready line is its own, whole, and in a log written since it opened; and so is the line of a start
    // that took the state root.
    let records = owner_records(&[DEAD, (LATER, Quiet, Nothing)]);
    let (opened_at, pid) = (FIRST_OPENED + HOUR, FIRST_PID + 1);
    let whole = daemon_line("runtime_ready", "success", &json!({"pid": pid}));
    let torn = whole[..whole.len() - 5].to_owned();
    for (case, written_at, log, expected) in [
        ("its own", opened_at, start_log(pid, Ready), Starts::Ready),
        (
            "from before",
            opened_at - 1,
            start_log(pid, Ready),
            Starts::None,
        ),
        (
            "another's",
            opened_at,
            start_log(FIRST_PID, Ready),
            Starts::Unready,
        ),
        ("torn", opened_at, torn, Starts::None),
        (
            "unready",
            opened_at,
            start_log(pid, Unready),
            Starts::Unready,
        ),
        (
            "unready, from before",
            opened_at - 1,
            start_log(pid, Unready),
            Starts::None,
        ),
    ] {
        let said = since(&records, &[(written_at, log)]);
        assert_eq!(said, Ok(expected), "{case}");
    }

    // Folded by a later owner: the last folded record stands in the checkpoint, and of every owner folded a
    // summary.
    let fold = |owners: &[Owner], folded: usize| {
        let records = owner_records(owners);
        let epochs = records[..folded]
            .chunk_by(|one, next| one["owner_epoch"] == next["owner_epoch"])
            .map(|owner| {
                json!({
                    "owner_epoch": owner[0]["owner_epoch"],
                    "pid": owner[0]["pid"],
                    "started_at_unix_ms": owner[0]["started_at_unix_ms"],
                    "first_revision": owner[0]["revision"],
                    "final_revision": owner[owner.len() - 1]["revision"],
                    "last_active": owner[owner.len() - 1]["active"],
                })
            })
            .collect::<Vec<_>>();
        let mut lines = vec![json!({
            "schema_version": "actingcommand.runtime-owner-checkpoint.v1",
            "last_record": records[folded - 1],
            "epochs": epochs,
        })];
        lines.extend_from_slice(&records[folded..]);
        lines
    };
    let alone = [(ASKED, Served, Ready)];
    assert_eq!(since(&fold(&alone, 3), &logs_of(&alone)), Ok(Starts::None));
    let both = [DEAD, STOPPED];
    for folded in [2, 3, 4] {
        let said = since(&fold(&both, folded), &logs_of(&both));
        assert_eq!(said, Ok(Starts::Ready), "{folded}");
    }
    // A later owner folded all before it: one after the asked one counts by its summary, one before it does
    // not, and without a log a start is told from an offline command by how much it wrote.
    let died = (FAILED, Died, Unready);
    let offline = (OFFLINE, Quiet, Nothing);
    for (case, owners, folded, expected) in [
        ("one that ran", [DEAD, STOPPED, died], 7, Starts::Ready),
        ("one before it", [STOPPED, DEAD, died], 7, Starts::Unready),
        (
            "a start without a log",
            [DEAD, (LATER, Served, Nothing), CUT],
            6,
            Starts::Unready,
        ),
        (
            "one that died without a log",
            [DEAD, (LATER, Died, Nothing), offline],
            5,
            Starts::Unready,
        ),
        ("offline alone", [DEAD, offline, CUT], 4, Starts::None),
    ] {
        let said = since(&fold(&owners, folded), &logs_of(&owners));
        assert_eq!(said, Ok(expected), "{case}");
    }

    let mut unsummarised = fold(&both, 3);
    unsummarised[0]["epochs"] = Value::Null;
    for journal in [vec![json!({"schema_version": "neutral"})], unsummarised] {
        let unread = since(&journal, &logs_of(&both)).expect_err("an unread journal is no answer");
        assert_eq!(unread.code().as_str(), "watchdog_journal_unrecognised");
    }
}
