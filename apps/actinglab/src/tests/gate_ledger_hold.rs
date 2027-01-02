// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285, the Lab's rows of the ledger holds (since 0.12.206; `runtime-client` 56;
// contracts/lab-two-entries.md §9.3, "Ledger holds"), served by the CLI module's code
// (`lab_ops::core_ops`) on the runtime client's scripted Runtime (loopback, a temporary state root),
// from a made-up install root whose `runtime\BUILD-MANIFEST.json` declares the Runtime's
// `runtime-client` revisions. Every request of every connection is written down in order. No device,
// no clock read, no sleep; a made-up alias.
// - t1: `ledger hold add` of a run sends one `LedgerHold` and nothing else, of a time of one
//   application one status read before it, with the alias that read gave; `release` sends its name; each
//   answers the Runtime's change beside `request_ledger_hold_completed`.
// - t2: `export` writes every hold of the Runtime's view to the file it names, and `import` of that
//   file sends exactly those holds; `list` answers the view as it is.
// - t3: a name, a reason, a run or a time that is none, a run beside a time, a file that is no export
//   and an export into a folder are refused before the Runtime is reached.
// - t4: from a root whose manifest declares 55, and from no root, every row is refused
//   `runtime_operation_unsupported` (`ledger_hold`) before any connection; the Runtime's refusal of a
//   change fails the row with its code.
// - t5: of the five rows the release alone is irreversible, which makes its tool `destructiveHint`: what
//   it lets go of the next cleaning may delete for good. An import only adds holds.

use super::*;
use crate::cli_module::{self, words};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    LedgerHeld, LedgerHold, LedgerHoldAction, LedgerHoldChange, LedgerHoldReason, LedgerHoldRow,
    LedgerHoldTarget, LedgerHoldView, LedgerHoldsFile, OwnerEpoch, RunId,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection, RuntimeInstanceStatus,
    RuntimeOperation, RuntimeReceiptState, RuntimeRequest, RuntimeResult, RuntimeStateSource,
};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Value, json};

const A: &str = "neutral.a";
const NOW: u64 = 1_700_000_000_000;
const LIMIT: u32 = 256;
/// The requests of every connection's handshake.
const HANDSHAKE: usize = 2;
/// The schema of a component interface declaration.
const SCHEMA: &str = "actingcommand.component-interfaces.v1";

fn ids() -> IdentifierIssuer {
    IdentifierIssuer::new().expect("identifier issuer")
}

fn a_run() -> RunId {
    *ids().mint_run_id().expect("run id").transport()
}

/// A run's id as a person gives it.
fn words_of(run: RunId) -> String {
    json!(run).as_str().expect("an id is text").to_owned()
}

/// The answer to a `Status`: the application in `owner_epoch`.
fn status_at(
    owner_epoch: OwnerEpoch,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let id = *ids().mint_instance_id().expect("instance id").transport();
        let instance = RuntimeInstanceStatus::new(A, id, false, 0, false, false, false)
            .expect("instance status");
        let status = RuntimeControlPlaneStatus::new(owner_epoch, vec![instance])
            .expect("scripted status")
            .with_source(RuntimeStateSource {
                instance_facts: None,
                runtime_facts: None,
                ledger_committed_head: 1,
                sampled_started_at_unix_ms: NOW,
                sampled_completed_at_unix_ms: NOW,
            })
            .expect("the status's sample");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

fn hold(name: &str, held: LedgerHeld) -> LedgerHold {
    LedgerHold {
        name: name.to_owned(),
        held,
        reason: LedgerHoldReason::new("looked at later").expect("a reason"),
        marked_by: "Lab-CLI".to_owned(),
        marked_at_unix_ms: NOW,
    }
}

/// A completed `LedgerHold` answered with `holds`, one in all.
fn completed(
    holds: Vec<LedgerHold>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::completed(
            request,
            RuntimeResult::LedgerHoldChanged {
                change: LedgerHoldChange {
                    holds,
                    unchanged: 0,
                    total: 1,
                    limit: LIMIT,
                },
            },
        )
    }
}

fn answered(view: LedgerHoldView) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send {
    move |request| ScriptedAnswer::completed(request, RuntimeResult::LedgerHoldsRead { view })
}

/// A program root below `base` whose manifest declares `runtime-client` [18, `max`].
fn program_root(base: &Path, name: &str, max: u64) -> PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    let manifest = json!({"interfaces": {
        "schema_version": SCHEMA,
        "speaks": {"runtime-client": [18, max]},
    }});
    fs::write(
        root.join("runtime").join("BUILD-MANIFEST.json"),
        manifest.to_string(),
    )
    .expect("a manifest");
    root
}

/// A temporary state root the CLI module's code reaches, and the guard of its variable.
fn state_root() -> (TempDir, PathBuf, RuntimeStateEnvGuard) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let guard = use_runtime_state_root(&state);
    (temp, state, guard)
}

/// The line the command line `ledger hold <line_words>` answers from the install root `root` and the
/// state root `state`, on a connection of its own, and its exit code.
fn run_line(root: Option<&Path>, state: &Path, line_words: &[&str]) -> (u8, Value) {
    let table = cli_module::table().expect("the operation table");
    let line = ["ledger", "hold"]
        .iter()
        .chain(line_words)
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let call = words::parse(table, &line)
        .unwrap_or_else(|outcome| panic!("{line:?} is read: {outcome:?}"));
    let place = || Place {
        state_root: Ok(state.to_path_buf()),
        root: root.map(Path::to_path_buf),
    };
    let exit = core_ops::answer(
        table.operation(&call.name).expect("the call's row"),
        &call.params,
        &Caller {
            place: &place,
            unlocated: "no state root",
            connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
            budget: None,
            cursor: CursorBinding::fresh(),
        },
    );
    (exit.code, exit.line.expect("the row's line"))
}

/// What a connection was asked after its handshake.
fn asked(record: &ScriptedConnectionRecord) -> Vec<RuntimeOperation> {
    record
        .requests
        .iter()
        .skip(HANDSHAKE)
        .map(|request| request.operation().clone())
        .collect()
}

#[test]
fn ledger_hold_t1_a_change_is_one_request_and_answers_the_runtimes() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", 56);
    let run = a_run();
    let of_run = hold("trial", LedgerHeld::Run { run_id: run });
    let of_time = hold(
        "evening",
        LedgerHeld::Range {
            instance_id: None,
            from_sequence: 1,
            to_sequence: 2,
            from_unix_ms: NOW - 5,
            to_unix_ms: NOW,
        },
    );
    let (made, ranged, gone) = (of_run.clone(), of_time.clone(), of_run.clone());
    let runtime = ScriptedRuntime::start(&state, |epoch| {
        vec![
            ScriptedConnection::new().request(completed(vec![made])),
            ScriptedConnection::new()
                .request(status_at(epoch))
                .request(completed(vec![ranged])),
            ScriptedConnection::new().request(completed(vec![gone])),
        ]
    });
    let run_words = words_of(run);
    let (from, to) = ((NOW - 5).to_string(), NOW.to_string());
    let lines: [&[&str]; 3] = [
        &[
            "add",
            "trial",
            "--run",
            &run_words,
            "--reason",
            "looked at later",
        ],
        &[
            "add",
            "evening",
            "--instance",
            A,
            "--from-unix-ms",
            &from,
            "--to-unix-ms",
            &to,
            "--reason",
            "looked at later",
        ],
        &["release", "trial"],
    ];
    let answers = lines.map(|line| run_line(Some(&root), &state, line));
    let record = runtime.finish();

    for ((code, line), expected) in answers.iter().zip([&of_run, &of_time, &of_run]) {
        assert_eq!(*code, 0, "{line}");
        assert_eq!(
            line["outcome"]["code"], "request_ledger_hold_completed",
            "{line}"
        );
        assert_eq!(line["holds"], json!([expected]), "{line}");
        assert_eq!(line["total"], 1, "{line}");
    }
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let reason = LedgerHoldReason::new("looked at later").expect("a reason");
    let [of_the_run, of_the_time, of_the_release] = &record.connections[..] else {
        panic!("three connections");
    };
    assert_eq!(
        asked(of_the_run),
        [RuntimeOperation::LedgerHold {
            action: LedgerHoldAction::Add {
                name: "trial".to_owned(),
                target: LedgerHoldTarget::Run { run_id: run },
                reason: reason.clone(),
            },
        }]
    );
    let of_the_time = asked(of_the_time);
    assert_eq!(of_the_time.len(), 2, "{of_the_time:?}");
    assert_eq!(json!(of_the_time[0])["operation"], "status");
    assert_eq!(
        of_the_time[1],
        RuntimeOperation::LedgerHold {
            action: LedgerHoldAction::Add {
                name: "evening".to_owned(),
                target: LedgerHoldTarget::Range {
                    instance_alias: Some(A.to_owned()),
                    from_unix_ms: NOW - 5,
                    to_unix_ms: NOW,
                },
                reason,
            },
        }
    );
    assert_eq!(
        asked(of_the_release),
        [RuntimeOperation::LedgerHold {
            action: LedgerHoldAction::Release {
                name: "trial".to_owned(),
            },
        }]
    );
}

#[test]
fn ledger_hold_t2_an_export_is_taken_in_again_as_it_was() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", 56);
    let holds = ["first", "second"].map(|name| hold(name, LedgerHeld::Run { run_id: a_run() }));
    let view = LedgerHoldView {
        holds: holds
            .iter()
            .map(|hold| LedgerHoldRow {
                hold: hold.clone(),
                instance_alias: None,
            })
            .collect(),
        held_files: 12,
        unread_rows: 1,
        unread_names: vec!["odd".to_owned()],
        limit: LIMIT,
    };
    let (listed, exported, taken) = (view.clone(), view.clone(), holds.to_vec());
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![
            ScriptedConnection::new().request(answered(listed)),
            ScriptedConnection::new().request(answered(exported)),
            ScriptedConnection::new().request(completed(taken)),
        ]
    });
    let out = temp.path().join("kept").join("holds.json");
    let out_words = out.display().to_string();
    let (list_code, list) = run_line(Some(&root), &state, &["list"]);
    let (export_code, export) = run_line(Some(&root), &state, &["export", "--out", &out_words]);
    let (import_code, import) = run_line(Some(&root), &state, &["import", &out_words]);
    let record = runtime.finish();

    assert_eq!(
        (list_code, export_code, import_code),
        (0, 0, 0),
        "{list} {export} {import}"
    );
    assert_eq!(
        list["outcome"]["code"],
        "request_ledger_hold_view_completed"
    );
    assert_eq!(list["holds"], json!(view.holds), "{list}");
    assert_eq!(list["unread_names"], json!(["odd"]), "{list}");
    assert_eq!(list["held_files"], 12, "{list}");
    let bytes = fs::read(&out).expect("the export");
    let file = serde_json::from_slice::<LedgerHoldsFile>(&bytes).expect("an export of holds");
    assert_eq!(file, LedgerHoldsFile::new(holds.to_vec()));
    assert_eq!(export["path"], json!(out_words), "{export}");
    assert_eq!(
        (&export["holds"], &export["unread_rows"]),
        (&json!(2), &json!(1)),
        "{export}"
    );
    assert!(record.unscripted.is_empty());
    let operations = record
        .connections
        .iter()
        .flat_map(asked)
        .collect::<Vec<_>>();
    assert_eq!(
        operations,
        [
            RuntimeOperation::LedgerHoldView,
            RuntimeOperation::LedgerHoldView,
            RuntimeOperation::LedgerHold {
                action: LedgerHoldAction::Import {
                    holds: holds.to_vec(),
                },
            },
        ]
    );
}

#[test]
fn ledger_hold_t3_what_the_words_say_wrong_is_refused_before_the_runtime() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", 56);
    let no_export = temp.path().join("other.json");
    fs::write(&no_export, b"{}").expect("a file");
    let missing = temp.path().join("none.json");
    let run = words_of(a_run());
    let text = |path: &Path| path.display().to_string();
    let (folder, no_export, missing) = (text(temp.path()), text(&no_export), text(&missing));
    // A Runtime that expects no connection: one made is recorded as unscripted.
    let runtime = ScriptedRuntime::start(&state, |_| Vec::new());
    let why = ["--reason", "looked at later"];
    let cases: [(&[&str], &str, &str); 11] = [
        (&["add", "A Name", "--run", &run], "<name>", "unusable"),
        (&["add", "a", "--run", "run"], "--run", "not_recognised"),
        (
            &["add", "a", "--run", &run, "--instance", A],
            "--instance",
            "conflicting",
        ),
        (
            &["add", "a", "--run", &run, "--to-unix-ms", "5"],
            "--to-unix-ms",
            "conflicting",
        ),
        (&["add", "a"], "--from-unix-ms", "required"),
        (
            &["add", "a", "--from-unix-ms", "5"],
            "--to-unix-ms",
            "required",
        ),
        (
            &["add", "a", "--from-unix-ms", "5", "--to-unix-ms", "4"],
            "--to-unix-ms",
            "conflicting",
        ),
        (&["release", "A Name"], "<name>", "unusable"),
        (&["export", "--out", &folder], "--out", "unusable"),
        (&["import", &no_export], "<file>", "unusable"),
        (&["import", &missing], "<file>", "unusable"),
    ];
    for (words, argument, problem) in cases {
        let line = match words[0] {
            "add" => [words, &why[..]].concat(),
            _ => words.to_vec(),
        };
        let (code, refused) = run_line(Some(&root), &state, &line);
        assert_ne!(code, 0, "{line:?}: {refused}");
        let outcome = &refused["outcome"];
        assert_eq!(outcome["code"], "actingctl_usage_invalid", "{line:?}");
        assert_eq!(
            (
                outcome["values"]["argument"].as_str(),
                outcome["values"]["argument_problem"].as_str()
            ),
            (Some(argument), Some(problem)),
            "{line:?}: {refused}"
        );
    }
    let (code, blank) = run_line(
        Some(&root),
        &state,
        &["add", "a", "--run", &run, "--reason", " "],
    );
    assert_ne!(code, 0, "{blank}");
    assert_eq!(
        blank["outcome"]["values"]["argument"], "--reason",
        "{blank}"
    );
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "refused before the Runtime is reached"
    );
}

#[test]
fn ledger_hold_t4_an_older_runtime_is_asked_nothing_and_a_refusal_fails_the_row() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let older = program_root(temp.path(), "declares-55", 55);
    let root = program_root(temp.path(), "install", 56);
    let import = temp.path().join("holds.json");
    fs::write(
        &import,
        serde_json::to_vec(&LedgerHoldsFile::new(Vec::new())).expect("an export"),
    )
    .expect("a file");
    let (import, out) = (
        import.display().to_string(),
        temp.path().join("out.json").display().to_string(),
    );
    let run = words_of(a_run());
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![ScriptedConnection::new().request(|request| {
            ScriptedAnswer::failed(
                request,
                RuntimeReceiptState::Denied,
                RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                    .with_receipt_values(Outcome::relayed("ledger_hold_unknown")),
            )
        })]
    });
    let lines: [&[&str]; 5] = [
        &["list"],
        &["add", "a", "--run", &run, "--reason", "looked at later"],
        &["release", "a"],
        &["export", "--out", &out],
        &["import", &import],
    ];
    for line in lines {
        for from in [Some(older.as_path()), None] {
            let (code, refused) = run_line(from, &state, line);
            assert_eq!(code, 1, "{line:?}: {refused}");
            let outcome = &refused["outcome"];
            assert_eq!(
                outcome["code"], "runtime_operation_unsupported",
                "{line:?}: {refused}"
            );
            assert_eq!(
                outcome["values"]["operation"], "ledger_hold",
                "{line:?}: {refused}"
            );
        }
    }
    let (code, refused) = run_line(Some(&root), &state, &["release", "a"]);
    let record = runtime.finish();
    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "ledger_hold_unknown",
        "the Runtime's code: {refused}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(record.connections.len(), 1);
}

#[test]
fn ledger_hold_t5_only_the_release_is_irreversible_and_says_so_before_it_is_called() {
    let table = cli_module::table().expect("the operation table");
    let rows = ["list", "add", "release", "export", "import"].map(|word| {
        let row = table
            .operation(&format!("ledger hold {word}"))
            .expect("the row");
        (word, row.writes, row.irreversible)
    });
    assert_eq!(
        rows,
        [
            ("list", false, false),
            ("add", true, false),
            ("release", true, true),
            ("export", false, false),
            ("import", true, false),
        ]
    );
    // The list of section 5 names it, and why the import, which only adds, is not on it.
    let contract = include_str!("../../../../contracts/lab-two-entries.md");
    let section = contract
        .split_once("## 5 Irreversible operations")
        .and_then(|(_, rest)| rest.split_once("- **The rule:**"))
        .map(|(list, _)| list)
        .expect("the list of section 5");
    assert!(section.contains("`ledger hold release`"), "{section}");
    assert!(
        section.contains("`ledger hold import` is not on the list"),
        "{section}"
    );
}
