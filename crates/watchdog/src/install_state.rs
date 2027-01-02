// SPDX-License-Identifier: AGPL-3.0-only

//! `<root>\install\current.json`, the installer's one unfinished operation (Workflow #421
//! INST-1, `contracts/install-cli.md`, "Documents"), as watchdog row 7a″ reads it.
//!
//! Workflow #434 LAB-4: moved unchanged from actingctl's `install::state` (the document, its
//! kinds and [`unfinished_operation`]) and `install::journal` (the operation id's form), so that
//! actingwatch's own tick reads it as actingctl's did. The installer (the Lab's rescue module;
//! `actingctl install` until Workflow #434 LAB-7) writes the document through these types and
//! reads them from here.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// The prefix of an operation id, `op-<unix ms>`.
pub const OPERATION_PREFIX: &str = "op-";

/// The schema of an operation's journal, `install\operations\op-<ms>.json`. C3 fix round 1 (the
/// coordinator's ruling on the review of C3, M1): moved here from the installer's
/// `install::journal` unchanged, so that row 7a″ reads the journal of an unfinished placement
/// ([`unfinished_operation`]) by the schema the installer writes it with.
pub const OPERATION_SCHEMA: &str = "actingcommand.install-operation.v1";

/// The kinds of operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    ReleaseStage,
    Adopt,
    Update,
    Rollback,
    // Workflow #421 INST-2: the formal stop with its hold, the installer's start, the release
    // of a hold.
    Stop,
    Start,
    ReleaseHold,
    // Workflow #434 LAB-3: the Lab's rescue module's `config replace` (and `config restore`),
    // which swaps the configuration file, and `place`, which places a bundle's game root. Neither
    // is on row 7a″'s pass list: while one is unfinished the watchdog stands aside. C3 fix round 1
    // (the coordinator's ruling on the review of C3, M1): but a placement that placed and checked
    // its items and owes only the release of its hold passes ([`unfinished_operation`]).
    ConfigReplace,
    PackPlace,
    // Workflow #453 S4: the rescue module's `new`, which builds a fresh root. Off row 7a″'s pass
    // list: while one is unfinished the watchdog stands aside (a watchdog before this kind reads
    // the file as unreadable and stands aside as well).
    New,
    // Workflow #453 S9: the Lab's rescue module's `vision place`, which places a vision root's
    // files while the Runtime is stopped. Not on row 7a″'s pass list either: while one is
    // unfinished the watchdog stands aside.
    VisionPlace,
    // External runners L3 (since 0.12.198): the Lab's rescue module's `external-runner host place`,
    // which adds one folder below `<root>\runner-hosts\` whether or not a Runtime runs, and changes
    // nothing a start reads. On row 7a″'s pass list.
    RunnerHostPlace,
}

/// `install\current.json`: the one unfinished operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Current {
    pub operation_id: String,
    pub kind: OperationKind,
    pub started_at_unix_ms: u64,
}

/// The Unix milliseconds an operation id names; `None` for anything else.
pub fn operation_ms(operation_id: &str) -> Option<u64> {
    let digits = operation_id.strip_prefix(OPERATION_PREFIX)?;
    if digits.is_empty() || digits.len() > 20 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Workflow #421 INST-1, watchdog row 7a″: `current.json` of `root` as the watchdog and a manual
/// start (the Lab's `restart`; `actingctl start` until Workflow #434 LAB-7) read it. `None` when
/// there is none, or when it names an unfinished `release stage` or `adopt`, which change only `install\` (review S1 F7: the row is for the
/// operations that swap program files, an update or a rollback and their undo); otherwise the
/// unfinished operation's id when the file can be read and names one, `Some(None)` when it
/// cannot. C3 fix round 1 (the coordinator's ruling on the review of C3, M1): `None` too when it
/// names a placement whose journal says it owes only the release of its hold
/// (`owes_only_its_release`).
pub fn unfinished_operation(root: &Path) -> Option<Option<String>> {
    let path = root.join("install").join("current.json");
    if !path.exists() {
        return None;
    }
    match read_json::<Current>(&path) {
        // Workflow #421 INST-2: a standalone stop, start or release of a hold swaps no program
        // file either. External runners L3: nor does the placement of a runner's host.
        Some(current)
            if matches!(
                current.kind,
                OperationKind::ReleaseStage
                    | OperationKind::Adopt
                    | OperationKind::Stop
                    | OperationKind::Start
                    | OperationKind::ReleaseHold
                    | OperationKind::RunnerHostPlace
            ) =>
        {
            None
        }
        // C3 fix round 1 (M1): a placement whose items are placed and checked swaps no file a start
        // reads any more; what it owes is the release of its hold, which the Runtime keeps and
        // restores by its reason at a start and which `op resume` hands back in whatever owner
        // epoch runs then. So it passes as an unfinished `release_hold` does: one busy instance
        // never keeps the whole Runtime from being started.
        Some(current)
            if current.kind == OperationKind::PackPlace
                && owes_only_its_release(root, &current.operation_id) =>
        {
            None
        }
        Some(current) => Some(
            Some(current.operation_id).filter(|operation_id| operation_ms(operation_id).is_some()),
        ),
        None => Some(None),
    }
}

/// C3 fix round 1 (the coordinator's ruling on the review of C3, M1): whether the journal of the
/// unfinished placement `operation_id` of `root` (`install\operations\<id>.json`,
/// [`OPERATION_SCHEMA`]) says it owes only the release of its hold: its own id and the kind
/// `pack_place`, not ended, neither undone nor rolled back; its steps the hold's `pause`, one or
/// more `pack_item` and one `post_check`, each `done`, and one `release_hold`, `started` with
/// `unreleased` in its evidence (what the release writes when its wait passed with an instance
/// still owed). Anything else, a journal that cannot be read or is not this shape above all, is
/// `false`: the watchdog stands aside rather than guess.
fn owes_only_its_release(root: &Path, operation_id: &str) -> bool {
    let Some(journal) = going_journal(root, operation_id, "pack_place") else {
        return false;
    };
    let Some(steps) = journal.get("steps").and_then(Value::as_array) else {
        return false;
    };
    let (mut items, mut checks, mut owed) = (0_usize, 0_usize, 0_usize);
    for step in steps {
        let kind = step.get("kind").and_then(Value::as_str);
        let state = step.get("state").and_then(Value::as_str);
        match (kind, state) {
            (Some("pause"), Some("done")) => {}
            (Some("pack_item"), Some("done")) => items += 1,
            (Some("post_check"), Some("done")) => checks += 1,
            (Some("release_hold"), Some("started"))
                if step
                    .get("evidence")
                    .and_then(|evidence| evidence.get("unreleased"))
                    .is_some_and(Value::is_array) =>
            {
                owed += 1;
            }
            _ => return false,
        }
    }
    items > 0 && checks == 1 && owed == 1
}

/// Workflow #513 (since 0.12.205; `contracts/runtime-watchdog.md`, "U"): whether the unfinished
/// operation `operation_id` of `root` has every file of its change in place and owes only the answer
/// of the Runtime it asked: a conditional handset binding, of one instance or of a group, or an
/// addition or removal with `--hot-only`, whose journal shows its swap `done`, its apply `started`,
/// no answer received or found, and no return begun. A start then reads files that belong together,
/// and nothing else can answer the request once its own Runtime is gone, so a tick starts one beside
/// it and names it. Every other state is `false`, a journal that cannot be read or is not this shape
/// above all. [`unfinished_operation`] names such an operation as before: the manual start, which
/// would stop a Runtime that may still be answering, and every other reader keep standing aside.
pub fn awaits_only_its_answer(root: &Path, operation_id: &str) -> bool {
    change_in_place(root, operation_id) == Some(Answered::Not)
}

/// Since 0.12.205: whether the unfinished operation `operation_id` of `root` is such a change whose
/// success is recorded, received or found, and which owes only its own end. Nothing is on its way any
/// more and its files stay, so a tick starts beside it and names it as above, and the manual start
/// (the Lab's `restart`) does not stand aside for it either.
pub fn owes_only_its_end(root: &Path, operation_id: &str) -> bool {
    change_in_place(root, operation_id) == Some(Answered::Done)
}

/// What the journal of a change whose files are all in place holds of its apply's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answered {
    Not,
    Done,
}

/// The answer recorded of the change [`awaits_only_its_answer`] and [`owes_only_its_end`] read;
/// `None` for a recorded refusal, a return begun and every other operation or shape.
fn change_in_place(root: &Path, operation_id: &str) -> Option<Answered> {
    let journal = going_journal(root, operation_id, "config_replace")?;
    let steps = journal.get("steps").and_then(Value::as_array)?;
    let shape = steps
        .iter()
        .map(|step| (step["kind"].as_str(), step["state"].as_str()))
        .collect::<Vec<_>>();
    let input = |name: &str| &journal["inputs"][name];
    match shape.as_slice() {
        [
            (Some("swap_file"), Some("done")),
            (Some(apply), Some("started")),
        ] => {
            let asked = match *apply {
                "apply_binding" => input("instance_binding"),
                "apply_group_binding" => input("instance_group_binding"),
                _ => return None,
            };
            let evidence = &steps[1]["evidence"];
            if !asked.is_object() {
                return None;
            }
            if evidence.is_null() {
                return Some(Answered::Not);
            }
            let going = evidence["settled_by"].is_null()
                && ["returning", "verified", "not_submitted"]
                    .iter()
                    .all(|member| evidence[*member] == false);
            if !going {
                return None;
            }
            answered(&[&evidence["receipt"], &evidence["ledger"]])
        }
        [
            (Some("guard_instance"), Some("done")),
            (Some("stage_file"), Some("done")),
            (Some("swap_file"), Some("done")),
            (Some("apply_change"), Some("started")),
        ] => {
            let evidence = &steps[0]["evidence"];
            let going = ["instance_add", "instance_remove"]
                .iter()
                .any(|name| input(name)["hot_only"] == true)
                && evidence["apply"]["request_id"].is_string()
                && evidence["settled_by"].is_null()
                && evidence["hand_back"].is_null()
                && evidence["returning"] == false;
            if !going {
                return None;
            }
            let reply = &evidence["apply"]["reply"];
            if reply.is_null() {
                return answered(&[&evidence["ledger"]]);
            }
            reply["applied"].is_object().then_some(Answered::Done)
        }
        _ => None,
    }
}

/// What the `proofs` of an apply say together, each null or `{terminal, rejected}` as the installer
/// writes one; `None` when one is a refusal or of another shape.
fn answered(proofs: &[&Value]) -> Option<Answered> {
    let mut found = Answered::Not;
    for proof in proofs.iter().filter(|proof| !proof.is_null()) {
        if !proof["terminal"].is_object() || !proof["rejected"].is_null() {
            return None;
        }
        found = Answered::Done;
    }
    Some(found)
}

/// The journal of the operation `operation_id` of `root` (`install\operations\<id>.json`) when it is
/// one of `kind` still going forward: its own id, not ended, neither undone nor rolled back. `None`
/// for any other, and for one that cannot be read.
fn going_journal(root: &Path, operation_id: &str, kind: &str) -> Option<Value> {
    operation_ms(operation_id)?;
    let path = root
        .join("install")
        .join("operations")
        .join(format!("{operation_id}.json"));
    let journal = read_json::<Value>(&path)?;
    let text = |member: &str| journal.get(member).and_then(Value::as_str);
    let unset = |member: &str| journal.get(member).is_none_or(Value::is_null);
    let going = text("schema_version") == Some(OPERATION_SCHEMA)
        && text("operation_id") == Some(operation_id)
        && text("kind") == Some(kind)
        && unset("finished_at_unix_ms")
        && unset("undo")
        && unset("rollback");
    going.then_some(journal)
}

/// A file of the installer read whole and parsed, a leading UTF-8 byte order mark skipped (as
/// the installer's `install::files::read_json` reads it); `None` when it cannot be read or is not
/// this shape.
fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(bytes).ok()
}
