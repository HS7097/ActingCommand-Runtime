// SPDX-License-Identifier: AGPL-3.0-only

// #503 SPC-1 (0.12.106; register §1.567; contracts/install-cli.md, "The Lab's rescue module",
// `place`): the plan of `place` holds every outcome key the zip's `schedule.json` names of a
// rule's outcome, held or not, to what the rule's pack declares (its `control.json`'s entry task,
// that task's `scheduling_outcome`), by the policy crate's one comparison; the first it does not
// declare refuses the placement in the plan, `pack_invalid` caused by
// `standard_pack_rule_outcome_undeclared`, before anything is held or written.
// - `spc1_l1_a_rule_stopping_on_an_undeclared_key_refuses_the_plan_and_place_writes_nothing`;
// - `spc1_l2_a_held_rule_stopping_on_an_undeclared_key_is_refused_alike`;
// - `spc1_l3_a_bundle_whose_rule_names_a_declared_key_is_planned`;
// - fix round 1, `spc1_l4_a_pack_whose_declaration_cannot_be_read_is_refused_in_the_plan`: a
//   bundle whose rule names its pack's outcome while the pack's entry task holds a
//   `scheduling_outcome` that does not read is refused by `place --plan` and by `place`,
//   `pack_invalid` naming the pack and its entry task's document, and nothing is written.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// sleep; every root is a temporary folder with neutral files.

use super::fixture::{BuildSpec, C1, FakeHost, code, live_root, run, speaks, word, write_json};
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
/// The neutral game and pack of the bundles (made-up ids, no real game).
pub(super) const GAME: &str = "neutral-game";
pub(super) const PACK: &str = "neutral.pack";
/// The rule of [`PACK`] in the bundle's `schedule.json`.
pub(super) const RULE: &str = "neutral.pack.rule";
/// The pack's entry task, which its `control.json` names.
pub(super) const ENTRY: &str = "neutral.entry";
const DECLARED: &str = "completed";
const UNDECLARED: &str = "gone";
/// The `package` range of the installer these tests run, and what each bundle declares.
const INSTALLER_PACKAGE: [u64; 2] = [3, 5];
const BUNDLE_PACKAGE: [u64; 2] = [3, 5];
const UNDECLARED_CODE: &str = "standard_pack_rule_outcome_undeclared";

/// The pack's two files: its `control.json`, naming its entry task, and that task's document,
/// whose one mapping declares [`DECLARED`].
fn pack_files() -> Vec<(String, Vec<u8>)> {
    let control = serde_json::to_vec(&json!({"entry_task_id": ENTRY})).expect("JSON");
    let task = serde_json::to_vec(&json!({
        "task_id": ENTRY,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": DECLARED, "effect": "no_designated_effect",
             "terminal_pages": ["page_b"]}
        ]}
    }))
    .expect("JSON");
    vec![
        (format!("packs/{PACK}/control.json"), control),
        (
            format!("packs/{PACK}/resources/operations/{ENTRY}/task.json"),
            task,
        ),
    ]
}

/// The bundle's `schedule.json`: [`RULE`] stopping on its own outcome `key`, its pack held when
/// `held`. The installer's readers read no other member of a rule.
fn schedule(key: &str, held: bool) -> Vec<u8> {
    let mut document = json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [{
            "id": RULE,
            "package_id": PACK,
            "trigger": {
                "kind": "clock",
                "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                             "every_ms": 3600000, "anchor_ms": 0}
            },
            "feedback_stop": {
                "kind": "outcome", "task_id": RULE, "outcome_key": key,
                "comparison": "eq", "value": {"type": "boolean", "value": true}
            }
        }]
    });
    if held {
        document["held"] = json!([{"package_id": PACK, "reason": "Fixture: held."}]);
    }
    serde_json::to_vec(&document).expect("JSON")
}

/// Writes to `path` a neutral bundle zip of [`GAME`]: the pack and `schedule`, every member
/// stored.
fn write_bundle(path: &Path, schedule: &[u8]) {
    write_bundle_of(path, schedule, pack_files());
}

/// [`write_bundle`] with the pack's files `files` (fix round 1).
pub(super) fn write_bundle_of(path: &Path, schedule: &[u8], files: Vec<(String, Vec<u8>)>) {
    let index = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": [{
            "package_id": PACK,
            "server": "neutral-server",
            "entry_task_id": ENTRY,
            "path": format!("packs/{PACK}"),
            "file_count": files.len(),
            "byte_count": files.iter().map(|(_, bytes)| bytes.len()).sum::<usize>(),
        }],
    }))
    .expect("JSON");
    let mut declared = speaks();
    declared["package"] = json!(BUNDLE_PACKAGE);
    let interfaces = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.component-interfaces.v1",
        "speaks": declared,
    }))
    .expect("JSON");
    let mut entries = vec![
        ("bundle.json".to_owned(), index),
        ("interfaces.json".to_owned(), interfaces),
        ("schedule.json".to_owned(), schedule.to_vec()),
    ];
    entries.extend(files);
    let mut writer = zip::ZipWriter::new(fs::File::create(path).expect("create the bundle"));
    for (name, bytes) in entries {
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

/// `place` of the bundle `zip` on `root`, only its plan when `plan_only`; a placement with the
/// authorization it names (`fixture::authorized`).
pub(super) fn place(host: &FakeHost, root: &Path, zip: &Path, plan_only: bool) -> (Value, u8) {
    let params = if plan_only {
        json!({"bundle": word(zip), "plan": true})
    } else {
        super::fixture::authorized(host, root, zip, json!({"bundle": word(zip)}))
    };
    rescue_line(host, root, "place", params)
}

/// The values of the first outcome with `code` anywhere in `line`.
pub(super) fn values_of<'a>(line: &'a Value, code: &str) -> Option<&'a Value> {
    match line {
        Value::Object(members) => {
            if members.get("code").and_then(Value::as_str) == Some(code) {
                return members.get("values");
            }
            members.values().find_map(|inner| values_of(inner, code))
        }
        Value::Array(items) => items.iter().find_map(|inner| values_of(inner, code)),
        _ => None,
    }
}

/// The number of journals of the root.
pub(super) fn journal_count(root: &Path) -> usize {
    fs::read_dir(root.join("install").join("operations"))
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().starts_with("op-"))
                .count()
        })
        .unwrap_or(0)
}

/// A root whose configuration names the standard-pack root `<base>\spc1-packs`, adopted, with the
/// empty game root of [`GAME`] in it; the installer declares [`INSTALLER_PACKAGE`], and the fake
/// Runtime runs one instance `neutral.a` bound to [`GAME`]. The root and the game root.
pub(super) fn prepared(base: &Path, host: &FakeHost) -> (PathBuf, PathBuf) {
    let root = live_root(base, "spc1", &BuildSpec::new(C1));
    let packs = base.join("spc1-packs");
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
    host.runtime.boot(&["neutral.a"]);
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        instance.game = Some(GAME.to_owned());
    }
    (root, game_root)
}

/// The plan and the placement of a bundle whose rule stops on [`UNDECLARED`], its pack held when
/// `held`: both refused `pack_invalid` caused by the new code at the rule's stop, the rule, its
/// pack and the key named; no pause, no journal, nothing in the game root.
fn refused_in_the_plan(held: bool) {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(temp.path(), &host);
    let before = journal_count(&root);
    let zip = temp.path().join("neutral-undeclared.zip");
    write_bundle(&zip, &schedule(UNDECLARED, held));
    let canonical = fs::canonicalize(&zip).expect("the canonical bundle");

    for plan_only in [true, false] {
        let (refused, exit) = place(&host, &root, &zip, plan_only);
        assert_eq!(exit, 1, "{refused}");
        assert_eq!(
            refused["outcome"]["code"], "install_command_refused",
            "{refused}"
        );
        assert_eq!(
            refused["outcome"]["values"]["install_refusal"], "pack_invalid",
            "{refused}"
        );
        let cause = values_of(&refused, UNDECLARED_CODE)
            .unwrap_or_else(|| panic!("no {UNDECLARED_CODE} in {refused}"));
        assert_eq!(cause["game"], GAME, "{cause}");
        assert_eq!(
            cause["path"],
            json!(canonical.join("schedule.json").to_string_lossy()),
            "{cause}"
        );
        assert_eq!(
            cause["json_pointer"], "/rules/0/feedback_stop/outcome_key",
            "{cause}"
        );
        assert_eq!(cause["task_id"], RULE, "{cause}");
        assert_eq!(cause["package_id"], PACK, "{cause}");
        assert_eq!(cause["outcome_key"], UNDECLARED, "{cause}");
    }
    assert!(
        host.runtime
            .calls
            .borrow()
            .iter()
            .all(|call| !call.starts_with("pause ")),
        "{:?}",
        host.runtime.calls.borrow()
    );
    assert_eq!(journal_count(&root), before, "no journal");
    assert!(
        fs::read_dir(&game_root)
            .expect("the game root")
            .next()
            .is_none(),
        "the game root holds nothing"
    );
}

#[test]
fn spc1_l1_a_rule_stopping_on_an_undeclared_key_refuses_the_plan_and_place_writes_nothing() {
    refused_in_the_plan(false);
}

#[test]
fn spc1_l2_a_held_rule_stopping_on_an_undeclared_key_is_refused_alike() {
    refused_in_the_plan(true);
}

// Fix round 1 (ruling 3): the rule stops on the key its pack would declare, but the pack's entry
// task holds a `scheduling_outcome` whose one mapping does not read (no `effect`, no
// `terminal_pages`): the plan cannot read what the pack declares, so `place --plan` and `place`
// are refused `pack_invalid` naming the pack, the game and its entry task's document, before
// anything is held or written; no rule is judged, so the new code is no cause.
#[test]
fn spc1_l4_a_pack_whose_declaration_cannot_be_read_is_refused_in_the_plan() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(temp.path(), &host);
    let before = journal_count(&root);
    let zip = temp.path().join("neutral-unreadable.zip");
    let files = pack_files()
        .into_iter()
        .map(|(name, bytes)| {
            if name.ends_with("task.json") {
                let task = json!({
                    "task_id": ENTRY,
                    "scheduling_outcome": {"mappings": [{"outcome_key": DECLARED}]}
                });
                (name, serde_json::to_vec(&task).expect("JSON"))
            } else {
                (name, bytes)
            }
        })
        .collect::<Vec<_>>();
    write_bundle_of(&zip, &schedule(DECLARED, false), files);
    let canonical = fs::canonicalize(&zip).expect("the canonical bundle");
    let task = canonical
        .join("packs")
        .join(PACK)
        .join("resources")
        .join("operations")
        .join(ENTRY)
        .join("task.json");

    for plan_only in [true, false] {
        let (refused, exit) = place(&host, &root, &zip, plan_only);
        assert_eq!(exit, 1, "{refused}");
        assert_eq!(
            refused["outcome"]["code"], "install_command_refused",
            "{refused}"
        );
        let values = &refused["outcome"]["values"];
        assert_eq!(values["install_refusal"], "pack_invalid", "{refused}");
        assert_eq!(values["package_id"], PACK, "{refused}");
        assert_eq!(values["game"], GAME, "{refused}");
        assert_eq!(values["path"], json!(task.to_string_lossy()), "{refused}");
        assert!(values_of(&refused, UNDECLARED_CODE).is_none(), "{refused}");
    }
    assert!(
        host.runtime
            .calls
            .borrow()
            .iter()
            .all(|call| !call.starts_with("pause ")),
        "{:?}",
        host.runtime.calls.borrow()
    );
    assert_eq!(journal_count(&root), before, "no journal");
    assert!(
        fs::read_dir(&game_root)
            .expect("the game root")
            .next()
            .is_none(),
        "the game root holds nothing"
    );
}

#[test]
fn spc1_l3_a_bundle_whose_rule_names_a_declared_key_is_planned() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _game_root) = prepared(temp.path(), &host);
    let zip = temp.path().join("neutral-declared.zip");
    write_bundle(&zip, &schedule(DECLARED, false));

    let (planned, exit) = place(&host, &root, &zip, true);
    assert_eq!(exit, 0, "{planned}");
    assert!(values_of(&planned, UNDECLARED_CODE).is_none(), "{planned}");
    let items = planned["plan"]["items"]
        .as_array()
        .expect("the plan's items")
        .iter()
        .map(|item| {
            format!(
                "{} {} {}",
                item["item"].as_str().unwrap_or_default(),
                item["kind"].as_str().unwrap_or_default(),
                item["state"].as_str().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        items,
        [
            "neutral.pack pack new",
            "bundle.json root new",
            "schedule.json root new"
        ],
        "{planned}"
    );
}
