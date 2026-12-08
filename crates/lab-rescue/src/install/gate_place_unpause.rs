// SPDX-License-Identifier: AGPL-3.0-only

// C3 (the coordinator's ruling of 12-08 on the Lab's gaps, "C3": the last step of a placement, the
// release of its own hold; `contracts/install-cli.md`, "A placement's release owed"): the rescue
// module's `place` on the fake host of `fixture.rs`, its fake Runtime and its fake clock, the
// instances bound to the bundle's game; a run takes an instance's lease at the first resume asked
// of it (`FakeRuntime::leased_at_resume`), and while it holds it the status shows the lease and a
// resume is refused `lease_queue_expired` after the Runtime's wait of its reconnect's turn.
// - `pu_a_busy_instance_freed_within_the_wait_is_released`: the run lets the instance go within
//   `install.hot.idle_wait_ms`: the release waits for it and asks again, the placement is done and
//   every pause of its hold is handed back, the operation ended;
// - `pu_an_instance_busy_past_the_wait_leaves_the_release_owed_for_op_resume`: the run holds the
//   instance past the wait: the answer is no refusal and no `runtime_not_running` but
//   `install_operation_interrupted`, caused by `instances_not_idle` naming the instance and the
//   hold's reason, and says what was placed, checked and owed, the hold kept, `next` naming `op
//   resume`; the operation stays unfinished with its step `release_hold` started and owing the
//   instance, which `op status` reads; once the run let go, `op resume` hands the pause back and
//   ends the operation;
// - `pu_a_refusal_before_any_write_still_hands_the_hold_back`: a refusal before anything is written
//   (the pause of one instance refused) ends as before: refused, the other instance's pause handed
//   back at once, nothing placed, nothing unfinished.
// Every id is neutral; no game is named.

use super::fixture::{
    BuildSpec, C1, FakeHost, code, live_root, run, speaks, tree, word, write_json,
};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The initiator the tests run the module as.
const WORD: Initiator = Initiator::LabRescue;
/// The neutral game, pack and table of the bundle (made-up ids).
const GAME: &str = "neutral-game";
const PACK: &str = "neutral.pack";
const TABLE: &str = "neutral_scores";
/// The `package` range the installer of these tests declares, and the one the bundle declares.
const INSTALLER_PACKAGE: [u64; 2] = [3, 10];
const BUNDLE_PACKAGE: [u64; 2] = [3, 5];
/// The pack's `control.json` (placeholder bytes).
const CONTROL: &[u8] = br#"{"neutral": 1}"#;
/// How long the run holds the instance in the first test (fake ms): well within the hot idle wait
/// (`install.hot.idle_wait_ms`, 600 s by default); and in the second: past it.
const LEASE_WITHIN_MS: u64 = 20_000;
const LEASE_PAST_MS: u64 = 3_600_000;

/// Writes a neutral bundle zip of [`GAME`] to `path`: `bundle.json` with the pack [`PACK`] and the
/// table [`TABLE`], the pack's `control.json`, the table and `interfaces.json` declaring
/// [`BUNDLE_PACKAGE`]; no `schedule.json`.
fn write_bundle(path: &Path) {
    let bundle = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": [{
            "package_id": PACK,
            "server": "neutral-server",
            "entry_task_id": "neutral.entry",
            "path": format!("packs/{PACK}"),
            "file_count": 1,
            "byte_count": CONTROL.len(),
        }],
        "tables": [TABLE],
    }))
    .expect("JSON");
    let table = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.table.v1",
        "game": GAME,
        "table_id": TABLE,
        "row_key": ["unit"],
        "columns": [
            {"name": "unit", "type": "key"},
            {"name": "score_milli", "type": "integer", "min": 0, "max": 100000}
        ],
        "rows": [["unit.a", 1000]]
    }))
    .expect("JSON");
    let mut declared = speaks();
    declared["package"] = json!(BUNDLE_PACKAGE);
    let interfaces = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.component-interfaces.v1",
        "speaks": declared,
    }))
    .expect("JSON");
    let mut writer = zip::ZipWriter::new(fs::File::create(path).expect("create the bundle"));
    for (name, bytes) in [
        ("bundle.json".to_owned(), bundle),
        ("interfaces.json".to_owned(), interfaces),
        (format!("packs/{PACK}/control.json"), CONTROL.to_vec()),
        (format!("tables/{TABLE}.json"), table),
    ] {
        writer
            .start_file(
                name,
                zip::write::FileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .expect("start a zip entry");
        writer.write_all(&bytes).expect("write a zip entry");
    }
    writer.finish().expect("finish the bundle");
}

/// A root `<base>\<name>` whose configuration names the standard-pack root `<base>\<name>-packs`,
/// adopted, with the empty game root of [`GAME`] in it; the installer declares
/// [`INSTALLER_PACKAGE`]. The root and the game root.
fn prepared(base: &Path, name: &str, host: &FakeHost) -> (PathBuf, PathBuf) {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let packs = base.join(format!("{name}-packs"));
    let game_root = packs.join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    let config_path = root.join("actingd.config.json");
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["standard_packs"] = json!({"root": packs});
    write_json(&config_path, &config);
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    host.installer_package.set(Some(INSTALLER_PACKAGE));
    (root, game_root)
}

/// The fake Runtime booted with `aliases`, each registered, unpaused and bound to [`GAME`].
fn boot(host: &FakeHost, aliases: &[&str]) {
    host.runtime.boot(aliases);
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        instance.game = Some(GAME.to_owned());
    }
}

/// The rescue row `name` with `params` on `root`, as [`WORD`]; its one line and exit code.
fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
    let context = Context {
        host,
        location: &location,
        initiator: WORD,
    };
    let params = match params {
        Value::Object(params) => params,
        _ => Map::new(),
    };
    match rescue::answer_with(&context, name, &params) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("{name}: a line, not {other:?}"),
    }
}

/// `place` of the bundle `zip` on `root`, with the authorization it names.
fn place(host: &FakeHost, root: &Path, zip: &Path) -> (Value, u8) {
    let params = super::fixture::authorized(host, root, zip, json!({"bundle": word(zip)}));
    rescue_line(host, root, "place", params)
}

fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

fn top_value<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
}

/// The names of the answer's steps, in order.
fn step_names(line: &Value) -> Vec<String> {
    line["steps"]
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .map(|step| step["step"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether an outcome of the line (the top or any link below it) carries `code` with `key` equal
/// to `value`.
fn carries(line: &Value, code: &str, key: &str, value: &Value) -> bool {
    match line {
        Value::Object(members) => {
            (members.get("code").and_then(Value::as_str) == Some(code)
                && members.get("values").and_then(|values| values.get(key)) == Some(value))
                || members
                    .values()
                    .any(|inner| carries(inner, code, key, value))
        }
        Value::Array(items) => items.iter().any(|inner| carries(inner, code, key, value)),
        _ => false,
    }
}

/// Every call of the fake Runtime that starts with `prefix`.
fn calls_of(host: &FakeHost, prefix: &str) -> Vec<String> {
    host.runtime
        .calls
        .borrow()
        .iter()
        .filter(|call| call.starts_with(prefix))
        .cloned()
        .collect()
}

/// Every journal of the root, by operation id.
fn journals(root: &Path) -> Vec<(String, Value)> {
    let directory = root.join("install").join("operations");
    let mut found = fs::read_dir(&directory)
        .expect("the journals")
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?.to_owned();
            id.starts_with("op-").then(|| {
                let journal = serde_json::from_slice(&fs::read(entry.path()).expect("a journal"))
                    .expect("journal JSON");
                (id, journal)
            })
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// The one journal written since `before`: its operation id and the journal.
fn new_journal(root: &Path, before: &[(String, Value)]) -> (String, Value) {
    let mut written = journals(root)
        .into_iter()
        .filter(|(id, _)| !before.iter().any(|(known, _)| known == id))
        .collect::<Vec<_>>();
    assert_eq!(written.len(), 1, "{written:?}");
    written.remove(0)
}

/// The journal of `operation_id` as it is on disk now.
fn journal_of(root: &Path, operation_id: &str) -> Value {
    let path = root
        .join("install")
        .join("operations")
        .join(format!("{operation_id}.json"));
    serde_json::from_slice(&fs::read(path).expect("the journal")).expect("journal JSON")
}

/// The operation `install\current.json` names, if any.
fn current(root: &Path) -> Option<String> {
    let path = root.join("install").join("current.json");
    let current: Value = serde_json::from_slice(&fs::read(path).ok()?).expect("current.json JSON");
    current["operation_id"].as_str().map(str::to_owned)
}

/// The journal's step of `kind` (its first).
fn step_of<'a>(journal: &'a Value, kind: &str) -> &'a Value {
    journal["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == kind))
        .unwrap_or_else(|| panic!("no step {kind}: {journal}"))
}

/// The sorted names of a JSON list.
fn sorted(list: &Value) -> Vec<String> {
    let mut names = list
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    names.sort();
    names
}

// C3b: A and B bound to the game; a run takes A at the release's first resume and holds it for
// `LEASE_WITHIN_MS`, within the hot idle wait. The release asks A once (refused: the run holds it),
// hands B back, waits while A's status shows the lease and asks A again once it is free: the
// placement is done, its hold not kept, both pauses handed back, the operation ended.
#[test]
fn pu_a_busy_instance_freed_within_the_wait_is_released() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _) = prepared(temp.path(), "freed", &host);
    boot(&host, &["neutral.a", "neutral.b"]);
    host.runtime
        .leased_at_resume
        .borrow_mut()
        .insert("neutral.a".to_owned(), LEASE_WITHIN_MS);
    let zip = temp.path().join("neutral-freed.zip");
    write_bundle(&zip);

    let before = journals(&root);
    let (placed, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(top_code(&placed), "install_command_done", "{placed}");
    assert_eq!(top_value(&placed, "operation"), "install_pack_place");
    assert_eq!(
        step_names(&placed),
        ["plan", "place", "schedule"],
        "{placed}"
    );
    assert!(
        !placed.to_string().contains("runtime_not_running"),
        "{placed}"
    );
    let placing = &placed["steps"][1]["result"];
    assert_eq!(placing["hold"]["kept"], json!(false), "{placed}");
    assert_eq!(
        sorted(&placing["hold"]["release"]["resumed"]),
        ["neutral.a", "neutral.b"],
        "{placed}"
    );

    assert_eq!(
        calls_of(&host, "resume "),
        [
            "resume neutral.a refused",
            "resume neutral.b",
            "resume neutral.a"
        ]
    );
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(host.runtime.pause_of("neutral.b"), None);

    let (operation_id, journal) = new_journal(&root, &before);
    assert_eq!(current(&root), None, "nothing is unfinished");
    assert!(!journal["finished_at_unix_ms"].is_null(), "{journal}");
    assert_eq!(
        journal["result"]["code"], "install_command_done",
        "{journal}"
    );
    let release = step_of(&journal, "release_hold");
    assert_eq!(release["state"], "done", "{journal}");
    assert_eq!(
        sorted(&release["evidence"]["resumed"]),
        ["neutral.a", "neutral.b"]
    );
    assert!(release["evidence"].get("unreleased").is_none(), "{journal}");
    assert_eq!(
        top_value(&placed, "install_operation_id"),
        operation_id.as_str()
    );
}

// C3a and C3c: A bound to the game; a run takes A at the release's first resume and holds it for
// `LEASE_PAST_MS`, past the hot idle wait. The answer is no refusal and no `runtime_not_running`:
// `install_operation_interrupted` of the placement, caused by `instances_not_idle` with `aliases`
// [A] and `hold_reason` the hold's reason, the Runtime's `lease_queue_expired` below it; its step
// `place` says what was placed (three items), checked (no failed row) and owed (A), its hold is
// kept and `next` names `op resume` of the operation. A stays paused with the hold. The operation
// stays unfinished (`current.json` names it), its step `release_hold` started and owing A, and
// `op status` reads both. Once the run let A go, `op resume` hands A's pause back and ends the
// operation done.
#[test]
fn pu_an_instance_busy_past_the_wait_leaves_the_release_owed_for_op_resume() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _) = prepared(temp.path(), "owed", &host);
    boot(&host, &["neutral.a"]);
    host.runtime
        .leased_at_resume
        .borrow_mut()
        .insert("neutral.a".to_owned(), LEASE_PAST_MS);
    let zip = temp.path().join("neutral-owed.zip");
    write_bundle(&zip);

    let before = journals(&root);
    let (owed, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 2, "{owed}");
    assert_eq!(top_code(&owed), "install_operation_interrupted", "{owed}");
    assert_eq!(top_value(&owed, "operation"), "install_pack_place");
    let (operation_id, journal) = new_journal(&root, &before);
    assert_eq!(
        top_value(&owed, "install_operation_id"),
        operation_id.as_str()
    );
    assert!(!owed.to_string().contains("runtime_not_running"), "{owed}");
    let reason = owed["hold"]["reason"]
        .as_str()
        .expect("the hold's reason")
        .to_owned();
    assert!(reason.starts_with("lab-place-"), "{owed}");
    assert!(
        carries(
            &owed,
            "install_command_refused",
            "install_refusal",
            &json!("instances_not_idle")
        ),
        "{owed}"
    );
    assert!(
        carries(
            &owed,
            "install_command_refused",
            "aliases",
            &json!(["neutral.a"])
        ),
        "{owed}"
    );
    assert!(
        carries(
            &owed,
            "install_command_refused",
            "hold_reason",
            &json!(reason)
        ),
        "{owed}"
    );
    assert!(
        owed.to_string().contains("\"lease_queue_expired\""),
        "{owed}"
    );
    assert_eq!(owed["hold"]["kept"], json!(true), "{owed}");
    assert_eq!(
        owed["next"]["resume"],
        json!(["op", "resume", operation_id]),
        "{owed}"
    );
    assert_eq!(step_names(&owed), ["plan", "place"], "{owed}");
    let placing = &owed["steps"][1]["result"];
    assert_eq!(
        placing["placed"].as_array().map(Vec::len),
        Some(3),
        "{owed}"
    );
    assert_eq!(placing["checks"]["failed"], json!([]), "{owed}");
    assert_eq!(
        placing["release"]["unreleased"],
        json!(["neutral.a"]),
        "{owed}"
    );
    assert_eq!(
        host.runtime.pause_of("neutral.a").as_deref(),
        Some(reason.as_str())
    );

    // Unfinished, its release owed.
    assert_eq!(current(&root).as_deref(), Some(operation_id.as_str()));
    assert!(journal["finished_at_unix_ms"].is_null(), "{journal}");
    let release = step_of(&journal, "release_hold");
    assert_eq!(release["state"], "started", "{journal}");
    assert_eq!(release["evidence"]["unreleased"], json!(["neutral.a"]));
    assert_eq!(release["evidence"]["reason"], json!(reason));
    assert_eq!(step_of(&journal, "post_check")["state"], "done");

    // `op status` reads the operation unfinished and, with its id, the step owed.
    let (status, exit) = rescue_line(&host, &root, "op status", json!({"op": operation_id}));
    assert_eq!(exit, 0, "{status}");
    assert_eq!(status["unfinished"]["operation_id"], json!(operation_id));
    assert_eq!(status["unfinished"]["kind"], "pack_place", "{status}");
    let read = step_of(&status["journal"], "release_hold");
    assert_eq!(read["state"], "started", "{status}");
    assert_eq!(read["evidence"]["unreleased"], json!(["neutral.a"]));

    // The run lets A go; `op resume` hands A back and ends the operation.
    host.runtime.leased_until.borrow_mut().clear();
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": operation_id}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(
        calls_of(&host, "resume ").last().map(String::as_str),
        Some("resume neutral.a")
    );
    assert_eq!(current(&root), None, "nothing is unfinished");
    let journal = journal_of(&root, &operation_id);
    assert!(!journal["finished_at_unix_ms"].is_null(), "{journal}");
    assert_eq!(
        journal["result"]["code"], "install_command_done",
        "{journal}"
    );
    let release = step_of(&journal, "release_hold");
    assert_eq!(release["state"], "done", "{journal}");
    assert_eq!(release["evidence"]["resumed"], json!(["neutral.a"]));
}

// The branches before anything is written stay as they were: A and B bound to the game, B's pause
// refused (twice: the hold asks once more after its queue cleared). The placement ends refused
// (`runtime_stop_failed` naming B), A's pause handed back at once (`hold` `kept: false`, `resumed`
// [A]), the game root as it was, no item placed, the operation ended with nothing unfinished.
#[test]
fn pu_a_refusal_before_any_write_still_hands_the_hold_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(temp.path(), "early", &host);
    let unchanged = tree(&game_root);
    boot(&host, &["neutral.a", "neutral.b"]);
    *host.runtime.refuse_pause.borrow_mut() = vec!["neutral.b".to_owned(), "neutral.b".to_owned()];
    let zip = temp.path().join("neutral-early.zip");
    write_bundle(&zip);

    let before = journals(&root);
    let (refused, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "runtime_stop_failed",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "alias"), "neutral.b", "{refused}");
    assert_eq!(refused["hold"]["kept"], json!(false), "{refused}");
    assert_eq!(refused["hold"]["release"]["resumed"], json!(["neutral.a"]));
    assert_eq!(calls_of(&host, "resume "), ["resume neutral.a"]);
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(host.runtime.pause_of("neutral.b"), None);
    assert_eq!(tree(&game_root), unchanged, "nothing was placed");

    let (_, journal) = new_journal(&root, &before);
    assert_eq!(current(&root), None, "nothing is unfinished");
    assert!(!journal["finished_at_unix_ms"].is_null(), "{journal}");
    assert_eq!(journal["result"]["code"], "install_command_refused");
    for step in journal["steps"].as_array().expect("the steps") {
        if step["kind"] == "pack_item" {
            assert_eq!(step["state"], "planned", "{journal}");
        }
    }
}
