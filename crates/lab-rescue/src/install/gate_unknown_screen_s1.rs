// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's rulings of 12-25 on the unknown screen, items 1 and 20
// (contracts/component-interfaces.md, the `package` row 57): the rescue module's `place` of a bundle
// whose `interrupts.json` writes the member `unknown_screen`, which declares `package` [57, 57].
// - `us1_a_bundle_that_writes_the_member_is_placed_by_this_build_and_refused_by_an_earlier_one`: an
//   installer whose range ends at 56 refuses it at its `package` edge, in the plan; this build's
//   places it.
// - `us1_a_member_past_a_bound_is_refused_in_the_plan`: the root files of the zip are read as every
//   reader reads them, so nothing is held or written for one the reader refuses.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// sleep; every root is a temporary folder with neutral files. The targets the member names are
// `standard-pack check`'s to look up, which the fixture's root does not carry.

use super::fixture::{
    BuildSpec, C1, FakeHost, authorized, code, live_root, run, speaks, word, write_json,
};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The neutral game and pack of the bundles (made-up ids, no real game).
const GAME: &str = "neutral-game";
const PACK: &str = "neutral.pack";
const INTERRUPTS: &str = "interrupts.json";
const CONTROL: &[u8] = br#"{"neutral": 1}"#;
/// The `package` revision that brought the member, and what a bundle that writes it declares.
const REVISION: u64 = 57;
const DECLARED: [u64; 2] = [REVISION, REVISION];

/// The bytes of an `interrupts.json` of [`GAME`] whose `unknown_screen` allows `max_presses`.
fn interrupts(max_presses: u32) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema_version": "actingcommand.interrupts.v1",
        "game": GAME,
        "interrupts": [],
        "unknown_screen": {
            "text_target": "unknown/text",
            "close_words": ["close-a"],
            "choice_words": ["choice-a"],
            "icon_targets": [],
            "positions": [{"id": "blank", "x": 20, "y": 560, "width": 60, "height": 60}],
            "back_key": false,
            "settle_ms": 8000,
            "after_press_ms": 2000,
            "max_presses": max_presses,
            "max_ms": 120_000
        }
    }))
    .expect("JSON")
}

/// Writes to `path` the bundle zip of [`GAME`] that declares [`DECLARED`], every member stored: its
/// pack, its page list and `interrupts` as its `interrupts.json`.
fn write_bundle(path: &Path, interrupts: &[u8]) {
    let to_bytes = |value: &Value| serde_json::to_vec(value).expect("JSON");
    let mut declared = speaks();
    declared["package"] = json!(DECLARED);
    let entries = [
        (
            "bundle.json".to_owned(),
            to_bytes(&json!({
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
            })),
        ),
        (
            "interfaces.json".to_owned(),
            to_bytes(&json!({
                "schema_version": "actingcommand.component-interfaces.v1",
                "speaks": declared,
            })),
        ),
        (
            "pages.json".to_owned(),
            to_bytes(&json!({
                "schema_version": "actingcommand.pages.v1",
                "game": GAME,
                "features": [PACK],
                "pages": [{"id": "home", "kind": "page"}],
            })),
        ),
        (INTERRUPTS.to_owned(), interrupts.to_vec()),
        (format!("packs/{PACK}/control.json"), CONTROL.to_vec()),
    ];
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

/// `place` of the bundle `zip` on `root`, with the authorization it names; its one line and exit
/// code.
fn place(host: &FakeHost, root: &Path, zip: &Path) -> (Value, u8) {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
    let context = Context {
        host,
        location: &location,
        initiator: Initiator::LabRescue,
    };
    let params = match authorized(host, root, zip, json!({"bundle": word(zip)})) {
        Value::Object(params) => params,
        _ => Map::new(),
    };
    match rescue::answer_with(&context, "place", &params) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("place: a line, not {other:?}"),
    }
}

/// The values of the first outcome with the code `wanted` anywhere in `line`.
fn values_of<'a>(line: &'a Value, wanted: &str) -> Option<&'a Value> {
    match line {
        Value::Object(members) => {
            if members.get("code").and_then(Value::as_str) == Some(wanted) {
                return members.get("values");
            }
            members.values().find_map(|inner| values_of(inner, wanted))
        }
        Value::Array(listed) => listed.iter().find_map(|inner| values_of(inner, wanted)),
        _ => None,
    }
}

/// The names of the root's operation journals.
fn journals(root: &Path) -> Vec<String> {
    let mut found = fs::read_dir(root.join("install").join("operations"))
        .expect("the journals")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("op-"))
        .collect::<Vec<_>>();
    found.sort();
    found
}

/// Whether the fake Runtime was asked to pause anything.
fn paused(host: &FakeHost) -> bool {
    host.runtime
        .calls
        .borrow()
        .iter()
        .any(|call| call.starts_with("pause "))
}

/// A root below `base` whose configuration names a standard-pack root, adopted, with the empty game
/// root of [`GAME`] in it; the installer declares the `package` range up to `max`, and the fake
/// Runtime runs one instance bound to [`GAME`]. The root and the game root.
fn prepared(base: &Path, host: &FakeHost, max: u64) -> (PathBuf, PathBuf) {
    fs::create_dir_all(base).expect("the base");
    let root = live_root(base, "unknown-screen", &BuildSpec::new(C1));
    let packs = base.join("unknown-screen-packs");
    let game_root = packs.join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    let config_path = root.join("actingd.config.json");
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["standard_packs"] = json!({"root": packs});
    write_json(&config_path, &config);
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    host.installer_package.set(Some([3, max]));
    host.runtime.boot(&["neutral.a"]);
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        instance.game = Some(GAME.to_owned());
    }
    (root, game_root)
}

/// Whether the game root holds nothing.
fn empty(game_root: &Path) -> bool {
    fs::read_dir(game_root)
        .expect("the game root")
        .next()
        .is_none()
}

// The `package` edge: an installer whose range ends at 56, every earlier build's, refuses a bundle
// that declares [57, 57] `interface_edge` at its `interfaces.json`, in the plan: no pause, no
// journal, nothing in the game root. This build's installer places the same bundle, its
// `interrupts.json` byte for byte.
#[test]
fn us1_a_bundle_that_writes_the_member_is_placed_by_this_build_and_refused_by_an_earlier_one() {
    let temp = TempDir::new().expect("tempdir");
    let zip = temp.path().join("neutral-unknown-screen.zip");
    write_bundle(&zip, &interrupts(8));

    let host = FakeHost::new(&temp.path().join("earlier-work"));
    let (root, game_root) = prepared(&temp.path().join("earlier"), &host, REVISION - 1);
    let before = journals(&root);
    let (refused, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["values"]["install_refusal"], "interface_edge",
        "{refused}"
    );
    let canonical = fs::canonicalize(&zip).expect("the canonical bundle");
    assert_eq!(
        refused["outcome"]["values"]["path"],
        json!(canonical.join("interfaces.json").to_string_lossy())
    );
    assert!(!paused(&host));
    assert_eq!(journals(&root), before);
    assert!(empty(&game_root), "the game root holds nothing");

    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(&temp.path().join("this"), &host, REVISION);
    let (placed, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(
        placed["outcome"]["code"], "install_command_done",
        "{placed}"
    );
    assert_eq!(
        fs::read(game_root.join(INTERRUPTS)).expect("the placed interrupts.json"),
        interrupts(8)
    );
}

// A bundle whose member allows more presses than its bound is `pack_invalid` caused by
// `standard_pack_root_invalid`, `unknown_screen_out_of_limits` at the member's pointer in the zip's
// `interrupts.json`, in the plan: no pause, no journal, nothing in the game root.
#[test]
fn us1_a_member_past_a_bound_is_refused_in_the_plan() {
    let temp = TempDir::new().expect("tempdir");
    let zip = temp.path().join("neutral-unknown-screen.zip");
    write_bundle(&zip, &interrupts(17));
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(&temp.path().join("this"), &host, REVISION);
    let before = journals(&root);
    let (refused, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["values"]["install_refusal"], "pack_invalid",
        "{refused}"
    );
    let cause = values_of(&refused, "standard_pack_root_invalid")
        .unwrap_or_else(|| panic!("no standard_pack_root_invalid in {refused}"));
    assert_eq!(
        cause["standard_pack_problem"], "unknown_screen_out_of_limits",
        "{cause}"
    );
    assert_eq!(cause["json_pointer"], "/unknown_screen/max_presses");
    let canonical = fs::canonicalize(&zip).expect("the canonical bundle");
    assert_eq!(
        cause["path"],
        json!(canonical.join(INTERRUPTS).to_string_lossy()),
        "{cause}"
    );
    assert!(!paused(&host));
    assert_eq!(journals(&root), before);
    assert!(empty(&game_root), "the game root holds nothing");
}
