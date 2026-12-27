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
// Fix round 1 (the coordinator's ruling on the review of C3):
// - `pu_s1_a_device_held_elsewhere_refuses_every_resume_until_it_is_free`: the shape of 12-08,
//   another instance's run holds the device the instance shares (`FakeRuntime::device_held_at_resume`,
//   INSTALL-BUSY HR4: from then on the instance's status shows the device's lease, as the Runtime's
//   does): the resume asked as the run took the device refused, none asked while the status shows
//   the lease, handed back once the device is free; done;
// - `pu_s1_an_instance_released_by_hand_while_owed_ends_at_op_resume`: another hand lifts the owed
//   instance's pause; `op resume` asks nothing and ends the operation done;
// - `pu_s2_an_instance_held_again_is_recorded_and_carried_through_op_resume`: the Runtime holds an
//   instance again at its resume: `held_again` in the done release, and, with another instance
//   owed, carried by `op resume` into the evidence it ends with;
// - `pu_s2_op_resume_with_no_runtime_ends_the_placement_and_keeps_the_hold`: the Runtime gone while
//   the release is owed: `op resume` refuses `runtime_not_running`, the operation ends, the hold
//   stays and `next` names `release_hold`;
// - `pu_s3_a_runtime_gone_during_the_wait_still_says_what_was_placed`: the Runtime goes away during
//   the release's first wait (INSTALL-BUSY HR4: right after its first refusal, the one ask the
//   release makes while the device is held): refused `runtime_not_running` as before, and the step
//   `place` names what was placed and checked;
// - `pu_m1_only_a_placement_owing_its_release_lets_the_runtime_start`: the watchdog's tick and the
//   Lab's start pass a placement that owes only its release, and still stand aside for one whose
//   items are not all placed and for a journal they cannot read or do not recognise.
// PLACE-OWN-PAUSE (`contracts/install-cli.md`, "What waits behind the placement's own pause"): a
// routine request the pause holds back (a startup package, a ladder) leaves the queue only once the
// pause is released, so neither wait of the placement waits for it once the queue has been quiet for
// as long as a person's run, which read its package before it queued, may wait in it (fix round 1):
// - `po_a_request_behind_the_placements_own_pause_does_not_hold_it_up`: queued throughout, with no
//   lease: the items are placed and the pause is handed back (before: refused `instances_not_idle`);
// - `po_the_release_asks_an_instance_whose_queue_waits_for_it`: queued only once the items are placed
//   and checked, on the same Runtime or on one started again since: handed back after that time
//   (before: owed past the wait);
// - `po_a_request_not_known_to_wait_behind_the_own_pause_keeps_the_instance_busy`: the same queue
//   under another party's pause, under none, under the own pause before it is `released` and on a
//   device withheld from every request, and (fix round 1) under the own pause while persons' runs
//   keep coming to it: refused after the whole wait, nothing placed, only the own pause handed back;
// - `po_a_pause_the_module_did_not_set_is_not_its_own`: the hold's reason alone does not make it so;
// - `po_a_run_that_holds_the_lease_is_waited_for`: a run holds the lease, from before the wait or
//   from right after its first read (a request the pause does not hold back): no item is placed
//   before it let go and the queue was quiet for that time again;
// - `po_a_request_that_joins_the_queue_starts_the_quiet_time_again` (fix round 1): a person's run
//   comes to the queue during either wait: nothing is placed, and the pause is not handed back,
//   while it may still wait there.
// Every id is neutral; no game is named.

use super::fixture::{
    BuildSpec, C1, FakeHost, code, live_root, run, speaks, tree, word, write_json,
};
use super::hold::{OwnedHold, waits_behind_own};
use super::host::Host;
use super::runtime::{InstanceSeen, PauseSeen};
use crate::agent_channel::Answer as Answered;
use crate::codes::ActingctlCode;
use crate::rescue::{self, Context};
use actingcommand_contract::SchedulingPauseReason;
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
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
/// Fix round 1 (S1, the shape of 12-08): how long (fake ms) another instance's run holds the device
/// from the release's first resume, within the hot idle wait.
const DEVICE_HELD_MS: u64 = 60_000;
/// The Runtime's own wait of a resume's reconnect turn, and the release's pause between rounds.
const CLAIM_WAIT_MS: u64 = actingcommand_contract::CONNECTION_PREPARATION_CLAIM_WAIT_MS;
const POLL_MS: u64 = 500;
// INSTALL-BUSY (HR4): the device stays held for many rounds after the refused ask, each of which
// would ask again were the status not to show the device's lease.
const _: () = assert!(DEVICE_HELD_MS > 4 * (CLAIM_WAIT_MS + POLL_MS));
/// The watchdog's tick clock, and an hour.
const TICK_T0: u64 = 1_800_000_000_000;
const HOUR_MS: u64 = 3_600_000;

/// Writes a neutral bundle zip of [`GAME`] to `path`: `bundle.json` with the pack [`PACK`] and the
/// table [`TABLE`], the pack's `control.json`, the table and `interfaces.json` declaring
/// [`BUNDLE_PACKAGE`]; no `schedule.json`. (PAUSE-EXPIRY fix round 2: `gate_pause_expiry` places
/// it too.)
pub(super) fn write_bundle(path: &Path) {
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
pub(super) fn prepared(base: &Path, name: &str, host: &FakeHost) -> (PathBuf, PathBuf) {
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
pub(super) fn boot(host: &FakeHost, aliases: &[&str]) {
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
pub(super) fn place(host: &FakeHost, root: &Path, zip: &Path) -> (Value, u8) {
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

/// Every step of `kind` of the journal, in order.
fn steps_of(journal: &Value, kind: &str) -> Vec<Value> {
    journal["steps"]
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .filter(|step| step["kind"] == kind)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Every program the host ran since its log held `from` lines (the steps it logged left out).
fn programs_since(host: &FakeHost, from: usize) -> Vec<String> {
    host.log.borrow()[from..]
        .iter()
        .filter(|line| !line.starts_with("step "))
        .cloned()
        .collect()
}

/// Fix round 1: a root `<base>\<name>` whose placement of the bundle owes the release of A (a run
/// takes A at the release's first resume and holds it past the hot idle wait): its host, the root
/// and the operation's id.
fn owing(base: &Path, name: &str) -> (FakeHost, PathBuf, String) {
    let host = FakeHost::new(&base.join(format!("{name}-work")));
    let (root, _) = prepared(base, name, &host);
    boot(&host, &["neutral.a"]);
    host.runtime
        .leased_at_resume
        .borrow_mut()
        .insert("neutral.a".to_owned(), LEASE_PAST_MS);
    let zip = base.join(format!("neutral-{name}.zip"));
    write_bundle(&zip);
    let (owed, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 2, "{owed}");
    assert_eq!(top_code(&owed), "install_operation_interrupted", "{owed}");
    let operation_id = current(&root).expect("the placement unfinished");
    (host, root, operation_id)
}

/// M1: a machine for the watchdog's tick (as `gate_inst1_update`'s), booted a day before it:
/// nothing runs under the root, and a start it asks for fails before any process exists.
struct TickMachine;

impl crate::watchdog::start::TickSeams for TickMachine {
    fn now_unix_ms(&self) -> u64 {
        TICK_T0
    }

    fn monotonic(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    fn pause(&self, _interval: std::time::Duration) {}

    fn host_probe(
        &self,
        _root_plain: &Path,
    ) -> Result<crate::watchdog::observe::HostProbe, Outcome> {
        Ok(crate::watchdog::observe::HostProbe {
            processes: Vec::new(),
            boot_unix_ms: Some(TICK_T0 - 24 * HOUR_MS),
        })
    }

    fn spawn(
        &self,
        _target: &crate::watchdog::start::Target<'_>,
        _entry: &Path,
        _log_file: fs::File,
        _log: &Path,
        _from_task: bool,
    ) -> Result<
        (
            &'static str,
            Box<dyn crate::watchdog::start::StartedProcess>,
        ),
        crate::watchdog::start::Attempt,
    > {
        Err(crate::watchdog::start::Attempt {
            method: "wmi",
            result: Err(Outcome::new(ActingctlCode::WmiStartFailed)),
            spawned: false,
        })
    }

    fn answering_owner(&self, _state_root: &Path) -> Option<crate::watchdog::decide::LiveOwner> {
        None
    }
}

/// M1: the owner journal of a Runtime that ended without a close an hour before the tick (it
/// crashed), which the watchdog would start, in the state root `state_root`.
fn crashed_owner(state_root: &Path) {
    let record = json!({
        "schema_version": "actingcommand.runtime-owner.v2",
        "revision": 1,
        "owner_epoch": "epoch_neutral",
        "pid": 100,
        "started_at_unix_ms": TICK_T0 - HOUR_MS,
        "active": true,
        "active_instances": [],
        "closed_at_unix_ms": null,
        "resource_disposition": "in_use",
    });
    fs::write(state_root.join("owner.lock"), format!("{record}\n")).expect("the owner journal");
}

/// M1: with the Runtime of `root` crashed (its owner journal in `state_root`), the Lab's start of
/// the root (the Lab's `restart`, `up` on an A/B root) up to its first refusal, and the
/// watchdog's tick.
fn gates(root: &Path, state_root: &Path) -> (Option<Outcome>, Outcome) {
    crashed_owner(state_root);
    let start =
        crate::runtime_start::start_refusal_for_test(root, &root.join("actingd.config.json"));
    let tick = crate::watchdog::tick_for_test(&TickMachine, root);
    (start, tick)
}

/// M1: row 7a″ stands aside for the unfinished operation `operation_id` of `root`: the tick answers
/// `watchdog_installer_unfinished` naming it and the Lab's start refuses with it.
fn stands_aside(root: &Path, state_root: &Path, operation_id: &str) {
    assert_eq!(
        crate::install::unfinished_operation(root),
        Some(Some(operation_id.to_owned()))
    );
    let (start, tick) = gates(root, state_root);
    let start = start.expect("the start refuses");
    assert_eq!(start.code().as_str(), "start_runtime_refused", "{start}");
    assert_eq!(
        start.causes()[0].outcome().code().as_str(),
        "watchdog_installer_unfinished",
        "{start}"
    );
    assert_eq!(
        tick.code().as_str(),
        "watchdog_installer_unfinished",
        "{tick}"
    );
    assert_eq!(
        tick.value("install_operation_id"),
        Some(&json!(operation_id)),
        "{tick}"
    );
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
// operation done; fix round 1 (S2): it runs the release alone, the game root as the placement left
// it, no check after the placement run again, every item's evidence as it was.
#[test]
fn pu_an_instance_busy_past_the_wait_leaves_the_release_owed_for_op_resume() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(temp.path(), "owed", &host);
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
    let placed_tree = tree(&game_root);
    let items = steps_of(&journal, "pack_item");
    assert_eq!(items.len(), 3, "{journal}");
    let checked = steps_of(&journal, "post_check");
    let logged = host.log.borrow().len();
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

    // S2: the release alone ran again: nothing placed again, no check run again.
    assert_eq!(tree(&game_root), placed_tree, "the game root as placed");
    assert_eq!(steps_of(&journal, "pack_item"), items, "{journal}");
    assert_eq!(steps_of(&journal, "post_check"), checked, "{journal}");
    let ran = programs_since(&host, logged);
    assert!(
        ran.iter()
            .all(|line| !line.contains("check-config") && !line.contains("standard-pack")),
        "{ran:?}"
    );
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

// HOLD-WAIT T3 (the coordinator's ruling HW1, HW4, HW5; contracts/install-cli.md, "No residue after
// a refusal"): the root's `install.stop.drain_timeout_ms` is the key's upper bound, 3 600 000, and
// the placement's pause step asks the Runtime for that drain as configured (its intent carries it:
// no shorter bound of the module's own). A run on B outlasts the hold's time, so the Runtime fails
// the pause of B `scheduling_pause_drain_incomplete` (`count` 1, the run still in flight) at the
// end of the drain and the grace, and lifts it, asking the run nothing. Fix round 1 (X1): that
// pause used the step's whole time, so it is not sent again (before it, it was sent once more and
// the drain waited twice): B is paused once, asking that drain. The placement ends refused
// `runtime_stop_failed` (`alias` B) caused by that failure: A's pause is handed back at once
// (`kept: false`), no pause is left, no file of the game root is touched, nothing is unfinished,
// and the pause step's evidence names no run stopped at a checkpoint.
#[test]
fn hold_wait_t3_a_placement_whose_hold_meets_a_long_run_changes_nothing_and_says_why() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = live_root(temp.path(), "long-run", &BuildSpec::new(C1));
    let game_root = temp.path().join("long-run-packs").join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    let config_path = root.join("actingd.config.json");
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["standard_packs"] = json!({"root": temp.path().join("long-run-packs")});
    config["install"] = json!({"stop": {
        "drain_timeout_ms": actingcommand_contract::MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS
    }});
    write_json(&config_path, &config);
    let adopted = run(&host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    host.installer_package.set(Some(INSTALLER_PACKAGE));
    let unchanged = tree(&game_root);
    boot(&host, &["neutral.a", "neutral.b"]);
    host.runtime
        .incomplete_pause
        .borrow_mut()
        .insert("neutral.b".to_owned(), 1);
    let zip = temp.path().join("neutral-long-run.zip");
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
    assert!(
        carries(
            &refused,
            "scheduling_pause_drain_incomplete",
            "count",
            &json!(1)
        ),
        "{refused}"
    );
    assert_eq!(refused["hold"]["kept"], json!(false), "{refused}");
    assert_eq!(refused["hold"]["release"]["resumed"], json!(["neutral.a"]));
    let asked = calls_of(&host, "pause neutral.b ");
    assert_eq!(asked.len(), 1, "B paused once: {asked:?}");
    assert!(
        asked.iter().all(|call| call.ends_with(" incomplete")),
        "{asked:?}"
    );
    let drains = host
        .runtime
        .pause_drains
        .borrow()
        .iter()
        .filter(|(alias, _, _)| alias == "neutral.b")
        .map(|(_, _, drain)| *drain)
        .collect::<Vec<_>>();
    assert_eq!(
        drains,
        [actingcommand_contract::MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS],
        "B's one pause asked the drain as configured"
    );
    assert_eq!(calls_of(&host, "resume "), ["resume neutral.a"]);
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(host.runtime.pause_of("neutral.b"), None);
    assert_eq!(tree(&game_root), unchanged, "nothing was placed");

    let (_, journal) = new_journal(&root, &before);
    assert_eq!(current(&root), None, "nothing is unfinished");
    assert!(!journal["finished_at_unix_ms"].is_null(), "{journal}");
    assert_eq!(journal["result"]["code"], "install_command_refused");
    let pause = step_of(&journal, "pause");
    assert_eq!(
        pause["intent"]["drain_timeout_ms"],
        json!(actingcommand_contract::MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS),
        "{journal}"
    );
    assert!(
        pause["evidence"]
            .get("runs_stopped_at_checkpoint")
            .is_none(),
        "{journal}"
    );
    for step in journal["steps"].as_array().expect("the steps") {
        if step["kind"] == "pack_item" {
            assert_eq!(step["state"], "planned", "{journal}");
        }
    }
}

// S1, the shape of 12-08: A bound to the game shares its device with an instance of another game,
// whose run takes the device at the release's first resume and holds it for `DEVICE_HELD_MS`,
// within the hot idle wait. The Runtime refuses that ask `lease_queue_expired` after its own wait.
// INSTALL-BUSY (HR4): from then on A's status shows the lease, the Runtime reading it by the
// device's key, so the release asks A nothing while the device is held (A's own lease never taken);
// once the device is free the next ask hands A back: the placement is done, its hold not kept, the
// operation ended. (Before HR4 the fake showed A's status empty all along and the release asked
// every round, each ask refused.)
#[test]
fn pu_s1_a_device_held_elsewhere_refuses_every_resume_until_it_is_free() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _) = prepared(temp.path(), "device", &host);
    boot(&host, &["neutral.a"]);
    host.runtime
        .device_held_at_resume
        .borrow_mut()
        .insert("neutral.a".to_owned(), DEVICE_HELD_MS);
    let zip = temp.path().join("neutral-device.zip");
    write_bundle(&zip);

    let before = journals(&root);
    let (placed, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(top_code(&placed), "install_command_done", "{placed}");
    assert!(
        !placed.to_string().contains("runtime_not_running"),
        "{placed}"
    );
    assert_eq!(
        step_names(&placed),
        ["plan", "place", "schedule"],
        "{placed}"
    );
    assert_eq!(
        placed["steps"][1]["result"]["hold"]["kept"],
        json!(false),
        "{placed}"
    );

    // A's own lease was never taken (the device's was). The ask made as the run took the device was
    // refused; while the status showed the device's lease nothing was asked (the hold lasted many
    // rounds of 500 ms, each of which would have asked again); once it was free, A was handed back.
    assert!(host.runtime.leased_until.borrow().is_empty());
    let asks = calls_of(&host, "resume ");
    assert_eq!(
        asks,
        ["resume neutral.a refused", "resume neutral.a"],
        "{asks:?}"
    );
    assert_eq!(host.runtime.pause_of("neutral.a"), None);

    let (_, journal) = new_journal(&root, &before);
    assert_eq!(current(&root), None, "nothing is unfinished");
    assert_eq!(
        journal["result"]["code"], "install_command_done",
        "{journal}"
    );
    let release = step_of(&journal, "release_hold");
    assert_eq!(release["state"], "done", "{journal}");
    assert_eq!(release["evidence"]["resumed"], json!(["neutral.a"]));
}

// S1: the release owed A (a run held it past the wait); then another hand lifts A's pause (a
// person's resume through the Runtime). `op resume` finds A no longer paused with the hold's reason,
// asks the Runtime nothing and ends the operation done, `current.json` retired.
#[test]
fn pu_s1_an_instance_released_by_hand_while_owed_ends_at_op_resume() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root, operation_id) = owing(temp.path(), "by-hand");
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == "neutral.a" {
            instance.pause = None;
        }
    }
    let asked = calls_of(&host, "resume ").len();

    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": operation_id}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert_eq!(
        calls_of(&host, "resume ").len(),
        asked,
        "nothing more asked"
    );
    assert_eq!(current(&root), None, "nothing is unfinished");
    let journal = journal_of(&root, &operation_id);
    assert!(!journal["finished_at_unix_ms"].is_null(), "{journal}");
    assert_eq!(
        journal["result"]["code"], "install_command_done",
        "{journal}"
    );
    assert_eq!(step_of(&journal, "release_hold")["state"], "done");
}

// S2: the Runtime holds B again at its resume (`instance.added`, as for an entry its start left
// unapplied). With A handed back at once, the placement is done and its release records B in
// `held_again`, not as resumed. With A owed instead (a run holds it past the wait), the owed release
// records B held again, and `op resume`, once A is free, carries B into the evidence the release
// ends with, beside A resumed.
#[test]
fn pu_s2_an_instance_held_again_is_recorded_and_carried_through_op_resume() {
    let temp = TempDir::new().expect("tempdir");
    for owed in [false, true] {
        let name = if owed { "again-owed" } else { "again" };
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let (root, _) = prepared(temp.path(), name, &host);
        boot(&host, &["neutral.a", "neutral.b"]);
        host.runtime
            .holds_at_release
            .borrow_mut()
            .push("neutral.b".to_owned());
        if owed {
            host.runtime
                .leased_at_resume
                .borrow_mut()
                .insert("neutral.a".to_owned(), LEASE_PAST_MS);
        }
        let zip = temp.path().join(format!("neutral-{name}.zip"));
        write_bundle(&zip);

        let before = journals(&root);
        let (placed, exit) = place(&host, &root, &zip);
        let (operation_id, journal) = new_journal(&root, &before);
        if owed {
            assert_eq!(exit, 2, "{placed}");
            assert_eq!(
                top_code(&placed),
                "install_operation_interrupted",
                "{placed}"
            );
            let release = step_of(&journal, "release_hold");
            assert_eq!(
                release["evidence"]["unreleased"],
                json!(["neutral.a"]),
                "{journal}"
            );
            assert_eq!(
                release["evidence"]["held_again"][0]["alias"], "neutral.b",
                "{journal}"
            );
            host.runtime.leased_until.borrow_mut().clear();
            let (resumed, exit) =
                rescue_line(&host, &root, "op resume", json!({"op": operation_id}));
            assert_eq!(exit, 0, "{resumed}");
            assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
        } else {
            assert_eq!(exit, 0, "{placed}");
            assert_eq!(top_code(&placed), "install_command_done", "{placed}");
        }

        assert_eq!(current(&root), None, "{name}: nothing is unfinished");
        let journal = journal_of(&root, &operation_id);
        let release = step_of(&journal, "release_hold");
        assert_eq!(release["state"], "done", "{name}: {journal}");
        assert_eq!(
            release["evidence"]["resumed"],
            json!(["neutral.a"]),
            "{name}: {journal}"
        );
        let held_again = &release["evidence"]["held_again"];
        assert_eq!(
            held_again.as_array().map(Vec::len),
            Some(1),
            "{name}: {journal}"
        );
        assert_eq!(held_again[0]["alias"], "neutral.b", "{name}: {journal}");
        assert_eq!(
            held_again[0]["reason"], "instance.added",
            "{name}: {journal}"
        );
        assert_eq!(host.runtime.pause_of("neutral.a"), None, "{name}");
        assert_eq!(
            host.runtime.pause_of("neutral.b").as_deref(),
            Some("instance.added"),
            "{name}"
        );
    }
}

// S2: the release owed A, then the Runtime went away (it crashed, or the machine restarted). `op
// resume` finds no Runtime: it refuses `runtime_not_running` and ends the operation, `current.json`
// retired; A stays paused with the hold, which the answer keeps, `next` naming `release_hold`.
#[test]
fn pu_s2_op_resume_with_no_runtime_ends_the_placement_and_keeps_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root, operation_id) = owing(temp.path(), "gone");
    let reason = host
        .runtime
        .pause_of("neutral.a")
        .expect("A paused by the hold");
    host.runtime.running.set(false);

    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": operation_id}));
    assert_eq!(exit, 1, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_refused", "{resumed}");
    assert_eq!(
        top_value(&resumed, "install_refusal"),
        "runtime_not_running",
        "{resumed}"
    );
    assert_eq!(resumed["hold"]["kept"], json!(true), "{resumed}");
    assert_eq!(resumed["hold"]["reason"], json!(reason), "{resumed}");
    assert!(resumed["next"]["release_hold"].is_array(), "{resumed}");
    assert_eq!(
        host.runtime.pause_of("neutral.a").as_deref(),
        Some(reason.as_str())
    );
    assert_eq!(current(&root), None, "the operation ended");
    let journal = journal_of(&root, &operation_id);
    assert!(!journal["finished_at_unix_ms"].is_null(), "{journal}");
    assert_eq!(
        journal["result"]["code"], "install_command_refused",
        "{journal}"
    );
}

// S3: A bound; another instance's run holds its device past the wait, and the Runtime goes away
// during the release's first wait (right after it refused A, INSTALL-BUSY HR4: the one ask the
// release makes while the status shows the device's lease; before HR4 the second of the asks made
// every round). The release refuses `runtime_not_running` as before, the hold kept on A and the
// operation ended; the answer's step `place` still names the three items placed and the checks,
// which passed.
#[test]
fn pu_s3_a_runtime_gone_during_the_wait_still_says_what_was_placed() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _) = prepared(temp.path(), "gone-early", &host);
    boot(&host, &["neutral.a"]);
    host.runtime
        .device_held_at_resume
        .borrow_mut()
        .insert("neutral.a".to_owned(), LEASE_PAST_MS);
    host.runtime.gone_after_refused.set(Some(1));
    let zip = temp.path().join("neutral-gone-early.zip");
    write_bundle(&zip);

    let before = journals(&root);
    let (stopped, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 1, "{stopped}");
    assert_eq!(top_code(&stopped), "install_command_refused", "{stopped}");
    assert_eq!(
        top_value(&stopped, "install_refusal"),
        "runtime_not_running",
        "{stopped}"
    );
    assert_eq!(calls_of(&host, "resume "), ["resume neutral.a refused"]);
    assert_eq!(stopped["hold"]["kept"], json!(true), "{stopped}");
    let reason = stopped["hold"]["reason"]
        .as_str()
        .expect("the hold's reason")
        .to_owned();
    assert_eq!(
        host.runtime.pause_of("neutral.a").as_deref(),
        Some(reason.as_str())
    );
    assert_eq!(step_names(&stopped), ["plan", "place"], "{stopped}");
    let placing = &stopped["steps"][1]["result"];
    assert_eq!(placing["game"], GAME, "{stopped}");
    assert_eq!(
        placing["placed"].as_array().map(Vec::len),
        Some(3),
        "{stopped}"
    );
    assert_eq!(placing["checks"]["failed"], json!([]), "{stopped}");

    let (_, journal) = new_journal(&root, &before);
    assert_eq!(current(&root), None, "the operation ended");
    assert_eq!(
        journal["result"]["code"], "install_command_refused",
        "{journal}"
    );
    assert_eq!(step_of(&journal, "release_hold")["state"], "started");
}

// M1: row 7a″ and a placement. One that placed and checked its items and owes only the release of
// its hold is no unfinished operation for the watchdog: its tick, with the Runtime crashed, goes on
// past the row, and the Lab's start is not refused by it. One stopped after its first item stands
// aside as before; so does one whose journal cannot be read, and one whose release is started with
// nothing recorded of what it owes (a stop during the release): neither is guessed to pass.
#[test]
fn pu_m1_only_a_placement_owing_its_release_lets_the_runtime_start() {
    let temp = TempDir::new().expect("tempdir");
    let base = temp.path();

    // Only the release owed: it passes.
    let (_, root, _) = owing(base, "owing");
    assert_eq!(crate::install::unfinished_operation(&root), None);
    let (start, tick) = gates(&root, &base.join("owing-state"));
    assert!(
        start
            .as_ref()
            .is_none_or(|start| !start.to_string().contains("watchdog_installer_unfinished")),
        "{start:?}"
    );
    assert_ne!(
        tick.code().as_str(),
        "watchdog_installer_unfinished",
        "{tick}"
    );
    assert_ne!(tick.code().as_str(), "watchdog_installer_busy", "{tick}");

    // Stopped after its first item, the others not placed: it stands aside.
    let host = FakeHost::new(&base.join("half-work"));
    let (root, _) = prepared(base, "half", &host);
    boot(&host, &["neutral.a"]);
    let zip = base.join("neutral-half.zip");
    write_bundle(&zip);
    host.crash_after.set(Some(2));
    let (stopped, _) = place(&host, &root, &zip);
    assert_eq!(
        top_code(&stopped),
        "install_operation_interrupted",
        "{stopped}"
    );
    let operation_id = current(&root).expect("the placement unfinished");
    let journal = journal_of(&root, &operation_id);
    assert!(
        steps_of(&journal, "pack_item")
            .iter()
            .any(|step| step["state"] == "planned"),
        "{journal}"
    );
    stands_aside(&root, &base.join("half-state"), &operation_id);

    // Owing its release, but its journal unreadable, or its release recorded without what it owes:
    // it stands aside.
    for name in ["unreadable", "unrecorded"] {
        let (_, root, operation_id) = owing(base, name);
        let path = root
            .join("install")
            .join("operations")
            .join(format!("{operation_id}.json"));
        if name == "unreadable" {
            fs::write(&path, b"{").expect("spoil the journal");
        } else {
            let mut journal = journal_of(&root, &operation_id);
            for step in journal["steps"].as_array_mut().expect("the steps") {
                if step["kind"] == "release_hold" {
                    step["evidence"] = Value::Null;
                }
            }
            write_json(&path, &journal);
        }
        stands_aside(&root, &base.join(format!("{name}-state")), &operation_id);
    }
}

/// PLACE-OWN-PAUSE: the steps of the placement of the bundle: its pause, the first of its three
/// items and its checks, before the release.
const PAUSE_STEP: usize = 1;
const FIRST_ITEM_STEP: usize = 2;
const CHECK_STEP: usize = 5;
/// Another party's pause.
const OTHER_PAUSE: &str = "operator.hold";
/// Fix round 1: the longest a person's run waits in the queue, and when one comes to it after a
/// wait of the placement began.
const PERSON_WAIT_MS: u64 = actingcommand_contract::DIRECT_TASK_RUN_CLAIM_WAIT_MS;
const JOINS_AFTER_MS: u64 = 30_000;
/// How long the queue must be quiet: as long as a person's run may wait in it, and 15 s more.
const QUIET_MS: u64 = PERSON_WAIT_MS + 15_000;
/// Fix round 1: how often a person's run comes to the queue in the row where they keep coming, how
/// long each waits there, and how many come: past the hot idle wait (600 s).
const COMES_EVERY_MS: u64 = 45_000;
const STAYS_MS: u64 = 40_000;
const COMING: u64 = 20;

/// PLACE-OWN-PAUSE: changes what the next status reads show of A.
fn change_a(host: &FakeHost, change: impl FnOnce(&mut InstanceSeen)) {
    let mut instances = host.runtime.instances.borrow_mut();
    let a = instances
        .iter_mut()
        .find(|instance| instance.alias == "neutral.a")
        .expect("A is registered");
    change(a);
}

/// PLACE-OWN-PAUSE: a routine request waits in A's queue from now on. It refuses no pause, as in
/// the Runtime (`FakeRuntime::queued_until` is a person's, which does).
fn queue_routine(host: &FakeHost) {
    change_a(host, |a| a.queued_requests = 1);
}

/// PLACE-OWN-PAUSE fix round 1: a person's run waits in A's queue from `from` until `until` (fake
/// ms), beside the routine request.
fn queue_person(host: &FakeHost, from: u64, until: u64) {
    host.runtime
        .queued_beside
        .borrow_mut()
        .push(("neutral.a".to_owned(), from, until));
}

/// PLACE-OWN-PAUSE: a placement of the bundle, A bound to the game, that stopped (a crash) after one
/// of its steps, unfinished.
struct Stopped {
    host: FakeHost,
    root: PathBuf,
    game_root: PathBuf,
    operation_id: String,
}

impl Stopped {
    /// On the root `<base>\<name>`, after its step `step`.
    fn after(base: &Path, name: &str, step: usize) -> Self {
        let host = FakeHost::new(&base.join(format!("{name}-work")));
        let (root, game_root) = prepared(base, name, &host);
        boot(&host, &["neutral.a"]);
        let zip = base.join(format!("neutral-{name}.zip"));
        write_bundle(&zip);
        host.crash_after.set(Some(step));
        let (stopped, _) = place(&host, &root, &zip);
        assert_eq!(
            top_code(&stopped),
            "install_operation_interrupted",
            "{name}: {stopped}"
        );
        let operation_id = current(&root).expect("the placement unfinished");
        Self {
            host,
            root,
            game_root,
            operation_id,
        }
    }

    /// `op resume` of it.
    fn resume(&self) -> (Value, u8) {
        rescue_line(
            &self.host,
            &self.root,
            "op resume",
            json!({"op": self.operation_id}),
        )
    }

    fn journal(&self) -> Value {
        journal_of(&self.root, &self.operation_id)
    }
}

// The dead end of 12-27: a routine request waits in A's queue when the placement pauses A, and no
// run holds A's lease. The request goes only once the pause is released: the placement places its
// items, checks them and hands A back.
#[test]
fn po_a_request_behind_the_placements_own_pause_does_not_hold_it_up() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(temp.path(), "own", &host);
    boot(&host, &["neutral.a"]);
    queue_routine(&host);
    let zip = temp.path().join("neutral-own.zip");
    write_bundle(&zip);

    let before = journals(&root);
    let (placed, exit) = place(&host, &root, &zip);
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(top_code(&placed), "install_command_done", "{placed}");
    assert!(game_root.join("bundle.json").is_file(), "{placed}");
    assert_eq!(calls_of(&host, "resume "), ["resume neutral.a"]);
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    let (_, journal) = new_journal(&root, &before);
    assert_eq!(current(&root), None, "nothing is unfinished");
    let release = step_of(&journal, "release_hold");
    assert_eq!(release["state"], "done", "{journal}");
    assert_eq!(release["evidence"]["resumed"], json!(["neutral.a"]));
}

// The release's own wait: the placement stopped after its checks, then a routine request came to wait
// behind its pause; in the second round the Runtime was started again meanwhile (its pause restored
// at revision 1 in a new owner epoch). `op resume` asks A once the queue has been quiet for as long
// as a person's run may wait in it (fix round 1) and ends the operation.
#[test]
fn po_the_release_asks_an_instance_whose_queue_waits_for_it() {
    let temp = TempDir::new().expect("tempdir");
    for name in ["release", "restarted"] {
        let stopped = Stopped::after(temp.path(), name, CHECK_STEP);
        if name == "restarted" {
            stopped.host.runtime.restart_restored();
        }
        queue_routine(&stopped.host);
        let from = stopped.host.now_unix_ms();
        let (resumed, exit) = stopped.resume();
        assert_eq!(exit, 0, "{name}: {resumed}");
        assert_eq!(
            top_code(&resumed),
            "install_command_done",
            "{name}: {resumed}"
        );
        assert!(
            stopped.host.now_unix_ms() >= from + QUIET_MS,
            "{name}: asked only after the quiet time"
        );
        assert_eq!(calls_of(&stopped.host, "resume "), ["resume neutral.a"]);
        assert_eq!(stopped.host.runtime.pause_of("neutral.a"), None, "{name}");
        assert_eq!(current(&stopped.root), None, "{name}: nothing unfinished");
        let journal = stopped.journal();
        assert_eq!(
            step_of(&journal, "release_hold")["evidence"]["resumed"],
            json!(["neutral.a"]),
            "{name}: {journal}"
        );
    }
}

// The same queue, no lease, but not known to wait behind the placement's own pause: another party's
// pause took its place, someone lifted it, it is not `released`, or the device is withheld from
// every request, so that a person's waits there too; or (fix round 1), the own pause `released`,
// persons' runs keep coming to the queue, one every `COMES_EVERY_MS`, so that it is never quiet for as
// long as one may wait. The placement waits as before and ends refused `instances_not_idle` naming
// A: no file of the game root touched, no item begun, its own pause handed back, another party's
// left.
#[test]
fn po_a_request_not_known_to_wait_behind_the_own_pause_keeps_the_instance_busy() {
    let temp = TempDir::new().expect("tempdir");
    for name in [
        "another-pause",
        "no-pause",
        "not-released",
        "withheld",
        "keep-coming",
    ] {
        let stopped = Stopped::after(temp.path(), name, PAUSE_STEP);
        let host = &stopped.host;
        let unchanged = tree(&stopped.game_root);
        queue_routine(host);
        match name {
            "another-pause" => host.runtime.pause_as("neutral.a", OTHER_PAUSE),
            "no-pause" => change_a(host, |a| a.pause = None),
            "not-released" => change_a(host, |a| {
                a.pause.as_mut().expect("A is paused").released = false;
            }),
            "keep-coming" => {
                let from = host.now_unix_ms();
                for run in 0..COMING {
                    let comes = from + run * COMES_EVERY_MS;
                    queue_person(host, comes, comes + STAYS_MS);
                }
            }
            _ => change_a(host, |a| a.device_withheld = true),
        }

        let (refused, exit) = stopped.resume();
        assert_eq!(exit, 1, "{name}: {refused}");
        assert_eq!(
            top_code(&refused),
            "install_command_refused",
            "{name}: {refused}"
        );
        assert_eq!(
            top_value(&refused, "install_refusal"),
            "instances_not_idle",
            "{name}: {refused}"
        );
        assert_eq!(
            top_value(&refused, "aliases"),
            &json!(["neutral.a"]),
            "{name}: {refused}"
        );
        assert_eq!(
            tree(&stopped.game_root),
            unchanged,
            "{name}: nothing placed"
        );
        assert_eq!(current(&stopped.root), None, "{name}: nothing unfinished");
        let journal = stopped.journal();
        assert!(
            steps_of(&journal, "pack_item")
                .iter()
                .all(|step| step["state"] == "planned"),
            "{name}: {journal}"
        );
        let left = (name == "another-pause").then_some(OTHER_PAUSE);
        assert_eq!(
            host.runtime.pause_of("neutral.a").as_deref(),
            left,
            "{name}"
        );
    }
}

// The hold's reason on an instance its pause steps did not pause (another hand set it) is not the
// placement's own pause, as its release judges too.
#[test]
fn po_a_pause_the_module_did_not_set_is_not_its_own() {
    let reason = SchedulingPauseReason::new("lab-place-1").expect("a pause reason");
    let a = BTreeSet::from(["neutral.a".to_owned()]);
    let instance = InstanceSeen {
        alias: "neutral.a".to_owned(),
        pause: Some(PauseSeen {
            reason: reason.clone(),
            revision: 1,
            expires_at_unix_ms: None,
            released: true,
        }),
        lease_active: false,
        queued_requests: 1,
        device_withheld: false,
        game: None,
    };
    let set = OwnedHold {
        paused: a.clone(),
        intended: a.clone(),
        global: None,
    };
    assert!(waits_behind_own(&instance, &reason, &set));
    let not_set = OwnedHold {
        paused: BTreeSet::new(),
        intended: a,
        global: None,
    };
    assert!(!waits_behind_own(&instance, &reason, &not_set));
}

// A run holds A's lease for `LEASE_WITHIN_MS` while A shows the own pause and a queued request: from
// before the wait, or from right after the wait's first read, which showed the request alone (a
// request the pause does not hold back, granted then). The first item is placed only once the run
// let A go and, fix round 1, the queue has been quiet since for as long as a person's run may wait
// in it (the operation is stopped right after it to see when); then the placement ends done.
#[test]
fn po_a_run_that_holds_the_lease_is_waited_for() {
    let temp = TempDir::new().expect("tempdir");
    for name in ["held", "granted"] {
        let stopped = Stopped::after(temp.path(), name, PAUSE_STEP);
        let host = &stopped.host;
        queue_routine(host);
        let from = host.now_unix_ms();
        let (leases, ms) = if name == "held" {
            (&host.runtime.leased_until, from + LEASE_WITHIN_MS)
        } else {
            (&host.runtime.leased_after_read, LEASE_WITHIN_MS)
        };
        leases.borrow_mut().insert("neutral.a".to_owned(), ms);

        host.crash_after.set(Some(FIRST_ITEM_STEP));
        let (waited, _) = stopped.resume();
        assert_eq!(
            top_code(&waited),
            "install_operation_interrupted",
            "{name}: {waited}"
        );
        let journal = stopped.journal();
        assert_eq!(
            steps_of(&journal, "pack_item")[0]["state"],
            "done",
            "{name}: {journal}"
        );
        assert!(
            host.now_unix_ms() >= from + LEASE_WITHIN_MS + QUIET_MS,
            "{name}: the first item waited for the run and the quiet time after it"
        );

        let (resumed, exit) = stopped.resume();
        assert_eq!(exit, 0, "{name}: {resumed}");
        assert_eq!(
            top_code(&resumed),
            "install_command_done",
            "{name}: {resumed}"
        );
        assert_eq!(host.runtime.pause_of("neutral.a"), None, "{name}");
    }
}

// Fix round 1 (the independent review's M1): a routine request waits behind the own pause all along,
// and `JOINS_AFTER_MS` into the wait a person's run, which read its package before it queued, comes to
// the queue and waits there as long as it may, no lease shown. The wait before the first item (the
// operation is stopped right after that item to see when it was placed) and the release's own each
// start the quiet time again at that read: the item is placed, and A is handed back, only once that
// time has passed since the run came, when it no longer waits, not when the time counted from the
// wait's start would have passed.
#[test]
fn po_a_request_that_joins_the_queue_starts_the_quiet_time_again() {
    let temp = TempDir::new().expect("tempdir");
    for (name, step) in [("joins-items", PAUSE_STEP), ("joins-release", CHECK_STEP)] {
        let stopped = Stopped::after(temp.path(), name, step);
        let host = &stopped.host;
        queue_routine(host);
        let joins = host.now_unix_ms() + JOINS_AFTER_MS;
        queue_person(host, joins, joins + PERSON_WAIT_MS);

        if step == PAUSE_STEP {
            host.crash_after.set(Some(FIRST_ITEM_STEP));
        }
        let (answer, _) = stopped.resume();
        assert!(
            host.now_unix_ms() >= joins + QUIET_MS,
            "{name}: waited for the run that joined: {answer}"
        );
        let journal = stopped.journal();
        if step == PAUSE_STEP {
            assert_eq!(
                steps_of(&journal, "pack_item")[0]["state"],
                "done",
                "{name}: {journal}"
            );
        } else {
            assert_eq!(
                top_code(&answer),
                "install_command_done",
                "{name}: {answer}"
            );
            assert_eq!(calls_of(host, "resume "), ["resume neutral.a"], "{name}");
            assert_eq!(host.runtime.pause_of("neutral.a"), None, "{name}");
        }
    }
}
