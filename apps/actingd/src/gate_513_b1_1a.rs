// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-1a (the coordinator's shape for changing instances while the Runtime runs): the
// daemon's reader of its own configuration file (`instance_change.rs`), on real files. A
// configuration of fixture entries (A and B, B naming `start_paused` `false`, unless a test names
// its own) is read and assembled as a start reads and assembles it; candidates are written beside
// it as `actingd.config.json.new-<ms>.part` and judged against it: an instance added, removed or
// changed; two instances changed; a top-level key changed, alone and beside one instance's change;
// the entries' order; an entry moved and changed, added before another, removed between two; a
// changed `instance_id`; a handset's entry; two entries of one alias or one id; a hash that is not
// the file's; a name that is no candidate's; a missing candidate; a candidate a start refuses; and
// the file itself. After every judgement the files under the temporary root are the files that
// were there before it: the reader writes nothing. The test (6) runs a Runtime host with the
// reader and sends the dry run through the client, so that the reader's candidate passes the
// host's own checks. Workflow #513 B1-H1 (the coordinator's rulings of 12-05): an Android handset
// added, against the private binding rows of the state root (written through the binding reader's
// own module) as the start read them and as the candidate's assembly reads them; fix round 1: and
// read and taken in use as an apply does, then judged against. Since 0.12.196 (the coordinator's ruling
// of 12-27): a bound handset's entry changed, on a phone of two applications beside an emulator, as
// production has one. Since 0.12.200: a handset bound anew, its private binding row alone changed. Since
// 0.12.201: an entry given another kind of device, an emulator for a phone and a phone for an emulator. The
// ids, names, serials and paths
// are made up; no device is touched.

use crate::codes::ActingdCode;
use crate::config;
use crate::instance_change::{ConfigReassembler, ReadConfig};
use actingcommand_contract::{
    DEVICE_BINDING_MEMBER, DeviceSystem, EventActor, EventSource, FactScalar, IdentifierIssuer,
    InstanceChangeKind, InstanceId, InstanceMemberChange, RuntimeFactRecord, handset_member_change,
    instance_member_change,
};
use actingcommand_lab_ops::devices::{self, AdbRun};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use actingcommand_runtime_host::{
    AddedInstance, AppliedConfiguration, HostCode, InstanceChangeRefusal, InstanceMode,
    InstanceReassembler, ReassembledCandidate, RuntimeHost, RuntimeHostConfig,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

const A: &str = "b1_1a.a";
const B: &str = "b1_1a.b";
const C: &str = "b1_1a.c";
const D: &str = "b1_1a.d";
const E: &str = "b1_1a.e";
/// The configuration file's name, which a candidate's name begins with.
const LIVE: &str = "actingd.config.json";

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// `id` as the configuration keys spell it.
fn id_text(id: InstanceId) -> String {
    match serde_json::to_value(id).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is text: {other}"),
    }
}

/// A fixture entry (no device) of `alias` and `id`.
fn entry(alias: &str, id: InstanceId) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "fixture_backend": {
            "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
            "max_inputs": 1
        }
    })
}

/// An emulator entry of `alias` and `id` bound by discovery to the emulator of `index`.
fn discovered(alias: &str, id: InstanceId, index: u16) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "application_id": "com.example.fixture",
        "instance_index": index,
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb"
    })
}

/// A handset entry on USB of `alias` and `id`.
fn handset(alias: &str, id: InstanceId) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "application_id": "com.example.fixture",
        "adb_path": "neutral-adb",
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb",
        "device": {"kind": "handset", "transport": "usb"}
    })
}

/// Workflow #513 B1-H1: an iOS handset's entry of `alias` and `id`: its application and its
/// device, no backend.
fn ios_handset(alias: &str, id: InstanceId) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "application_id": "com.example.fixture",
        "device": {"kind": "handset", "system": "ios"}
    })
}

/// Workflow #513 B1-H1: the made-up serial of the private binding rows.
const SERIAL: &str = "TESTSERIAL0513";
/// Workflow #513 B1-H1: when a row was bound, and when it was bound again.
const BOUND_AT_UNIX_MS: u64 = 1_700_000_000_513;
const BOUND_AGAIN_UNIX_MS: u64 = 1_700_000_000_514;

/// Workflow #513 B1-H1: an Android handset's private binding row of `alias`, bound at
/// `bound_at_unix_ms` to its own made-up serial.
fn row(alias: &str, bound_at_unix_ms: u64) -> Value {
    json!({
        "alias": alias,
        "serial": format!("{SERIAL}-{alias}"),
        "bound_at_unix_ms": bound_at_unix_ms,
        "bound_via": "cli"
    })
}

/// Workflow #513 B1-H1: the private binding file of the state root under `root` (the
/// configuration's `state` directory) holding `rows`, written through the binding reader's module.
/// Workflow #437 AG-1 fix round 1: of version 2 when one of the rows is an iOS row, as the binding
/// reader writes it.
fn bind(root: &Path, rows: Vec<Value>) {
    let schema = if rows.iter().any(|row| row.get("system").is_some()) {
        actingcommand_contract::DEVICE_BINDINGS_SCHEMA_V2
    } else {
        actingcommand_contract::DEVICE_BINDINGS_SCHEMA
    };
    config::write_private_file_for_test(
        &root.join("state"),
        &serde_json::to_vec(&json!({"schema": schema, "bindings": rows}))
            .expect("the binding file"),
    );
}

/// The configuration file's JSON around `entries`, its state root under `root`.
fn file(root: &Path, entries: Vec<Value>) -> Value {
    json!({
        "schema_version": "actingcommand.actingd.config.v1",
        "state_root": root.join("state"),
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": entries,
    })
}

/// Writes `value` to `path` and returns the bytes' `sha256:<hex>`.
fn write(path: &Path, value: &Value) -> String {
    let bytes = serde_json::to_vec_pretty(value).expect("the file's bytes");
    fs::write(path, &bytes).expect("write the file");
    actingcommand_runtime_config::sha256_text(&bytes)
}

/// Every path under `root`, at any depth.
fn listing(root: &Path) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for listed in fs::read_dir(&directory).expect("list the directory") {
            let path = listed.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.insert(path);
        }
    }
    paths
}

/// The configuration in use as a start reads and assembles it, and its reader.
struct InUse {
    root: TempDir,
    ids: Vec<InstanceId>,
    json: Value,
    reader: ConfigReassembler,
}

/// The rows of the instance `id` in `candidate`'s manifest whose key ends with `member`.
fn has_row(candidate: &ReassembledCandidate, id: InstanceId, member: &str) -> bool {
    let key = format!("instance.{}.{member}", id_text(id));
    candidate
        .manifest
        .parameters
        .iter()
        .any(|row| row.key == key)
}

/// The configuration of `entries` (their ids `ids`) written as `actingd.config.json` under a new
/// root, read and assembled as a start reads and assembles it, and its reader.
fn in_use_of(ids: Vec<InstanceId>, entries: Vec<Value>) -> InUse {
    in_use_bound(ids, entries, None)
}

/// [`in_use_of`], with the private binding file of the state root holding `rows` first when
/// `rows` is given (Workflow #513 B1-H1).
fn in_use_bound(ids: Vec<InstanceId>, entries: Vec<Value>, rows: Option<Vec<Value>>) -> InUse {
    let root = TempDir::new().expect("tempdir");
    if let Some(rows) = rows {
        bind(root.path(), rows);
    }
    let json = file(root.path(), entries);
    in_use_written(root, ids, json)
}

/// The configuration `json` (its instances' ids `ids`) written as `actingd.config.json` under
/// `root`, read and assembled as a start reads and assembles it, and its reader.
fn in_use_written(root: TempDir, ids: Vec<InstanceId>, json: Value) -> InUse {
    let live = root.path().join(LIVE);
    write(&live, &json);
    let read_file = config::load(&live).expect("the file reads");
    let read = ReadConfig::of(&read_file);
    let assembly = crate::assemble_configuration(read_file)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let reader = read
        .reassembler(assembly.device_bindings, &assembly.device_groups)
        .expect("a file the start's reader read has a canonical form");
    InUse {
        root,
        ids,
        json,
        reader,
    }
}

/// A and B, B naming `start_paused` `false`.
fn in_use() -> InUse {
    let ids = vec![instance_id(), instance_id()];
    let mut b = entry(B, ids[1]);
    b["start_paused"] = json!(false);
    let entries = vec![entry(A, ids[0]), b];
    in_use_of(ids, entries)
}

impl InUse {
    /// The configuration in use's JSON.
    fn json(&self) -> Value {
        self.json.clone()
    }

    /// `value` written as the candidate `actingd.config.json.new-<ms>.part`, judged with its own
    /// hash.
    fn judge(&self, ms: u64, value: &Value) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        let part = format!("{LIVE}.new-{ms}.part");
        let sha256 = write(&self.root.path().join(&part), value);
        self.judge_part(&part, &sha256)
    }

    /// The candidate `part` judged with `sha256`; the files under the root are as they were.
    fn judge_part(
        &self,
        part: &str,
        sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        let before = listing(self.root.path());
        let judged = self.reader.reassemble_candidate(part, sha256);
        assert_eq!(
            listing(self.root.path()),
            before,
            "the reader writes nothing: {part}"
        );
        judged
    }
}

fn refused(judged: Result<ReassembledCandidate, InstanceChangeRefusal>) -> InstanceChangeRefusal {
    match judged {
        Ok(candidate) => panic!("refused, not judged {candidate:?}"),
        Err(refusal) => refusal,
    }
}

// (1) An instance added, removed or changed alone: the answer names its kind, its alias and its
// id (an added instance's from the candidate, any other's from the configuration in use), and for
// a change the entry's members that differ; the candidate's manifest has the added instance's row
// and not the removed one's. The file itself is no change.
#[test]
fn b1_1a_actingd_one_instance_added_removed_or_changed_is_named_with_its_members() {
    let in_use = in_use();
    let added = instance_id();
    let mut with_c = in_use.json();
    let mut c = entry(C, added);
    c["start_paused"] = json!(true);
    with_c["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(c);
    let judged = in_use.judge(1, &with_c).expect("an instance added");
    assert_eq!(judged.kind, InstanceChangeKind::Add);
    assert_eq!(judged.instance, Some((C.to_owned(), added)));
    assert!(judged.changed_members.is_empty());
    assert!(has_row(&judged, added, "start_paused"), "{judged:?}");

    let mut without_b = in_use.json();
    without_b["instances"]
        .as_array_mut()
        .expect("the entries")
        .pop();
    let judged = in_use.judge(2, &without_b).expect("an instance removed");
    assert_eq!(judged.kind, InstanceChangeKind::Remove);
    assert_eq!(judged.instance, Some((B.to_owned(), in_use.ids[1])));
    assert!(judged.changed_members.is_empty());
    assert!(
        !has_row(&judged, in_use.ids[1], "start_paused"),
        "{judged:?}"
    );

    let mut changed = in_use.json();
    changed["instances"][1]["start_paused"] = json!(true);
    changed["instances"][1]["stuck_recovery"] = json!(false);
    let judged = in_use.judge(3, &changed).expect("an instance changed");
    assert_eq!(judged.kind, InstanceChangeKind::Change);
    assert_eq!(judged.instance, Some((B.to_owned(), in_use.ids[1])));
    assert_eq!(judged.changed_members, ["start_paused", "stuck_recovery"]);

    let judged = in_use.judge(4, &in_use.json()).expect("the file itself");
    assert_eq!(judged.kind, InstanceChangeKind::Unchanged);
    assert_eq!(judged.instance, None);
    assert!(judged.changed_members.is_empty());
    assert!(
        has_row(&judged, in_use.ids[1], "start_paused"),
        "{judged:?}"
    );
}

// (2) What is no one instance's change is refused `not_single_instance` with the key paths that
// differ: both instances changed (each entry's path by alias), a top-level key alone and beside one
// instance's change (that instance's entry left out of the comparison), the entries' order. A
// changed `instance_id` is one instance's change this slice does not make: `unsupported_change`
// with the member's path.
#[test]
fn b1_1a_actingd_a_change_of_more_than_one_instance_is_refused_with_its_key_paths() {
    let in_use = in_use();
    let mut both = in_use.json();
    both["instances"][0]["start_paused"] = json!(true);
    both["instances"][1]["start_paused"] = json!(true);
    let refusal = refused(in_use.judge(5, &both));
    assert_eq!(refusal.problem(), InstanceChangeProblem::NotSingleInstance);
    assert_eq!(
        refusal.keys(),
        [
            format!("instances[{A}].start_paused"),
            format!("instances[{B}].start_paused")
        ]
    );

    let mut top = in_use.json();
    top["frame_retention_dedup_lab"] = json!(true);
    let refusal = refused(in_use.judge(6, &top));
    assert_eq!(refusal.problem(), InstanceChangeProblem::NotSingleInstance);
    assert_eq!(refusal.keys(), ["frame_retention_dedup_lab".to_owned()]);

    let mut top_and_one = top.clone();
    top_and_one["instances"][1]["start_paused"] = json!(true);
    let refusal = refused(in_use.judge(7, &top_and_one));
    assert_eq!(refusal.problem(), InstanceChangeProblem::NotSingleInstance);
    assert_eq!(refusal.keys(), ["frame_retention_dedup_lab".to_owned()]);

    let mut reordered = in_use.json();
    reordered["instances"]
        .as_array_mut()
        .expect("the entries")
        .reverse();
    let refusal = refused(in_use.judge(8, &reordered));
    assert_eq!(refusal.problem(), InstanceChangeProblem::NotSingleInstance);
    assert_eq!(refusal.keys(), ["instances".to_owned()]);

    let mut renumbered = in_use.json();
    renumbered["instances"][1]["instance_id"] = json!(instance_id());
    let refusal = refused(in_use.judge(9, &renumbered));
    assert_eq!(refusal.problem(), InstanceChangeProblem::UnsupportedChange);
    assert_eq!(refusal.keys(), [format!("instances[{B}].instance_id")]);
}

// (3) The candidate's name, read, hash and start, each before the comparison: a name that is no
// candidate's beside the file (`candidate_name_invalid`, nothing read); a candidate that is not
// there (`candidate_unreadable`); a hash that is not the candidate's (`config_changed`); a
// candidate a start refuses (`candidate_invalid`).
#[test]
fn b1_1a_actingd_the_candidates_name_hash_and_start_are_judged_before_it_is_compared() {
    let in_use = in_use();
    let value = in_use.json();
    let sha256 = write(&in_use.root.path().join("written.json"), &value);
    for part in [
        format!("{LIVE}.new-.part"),
        format!("{LIVE}.new-1a.part"),
        format!("{LIVE}.new-1.part.json"),
        "other.json.new-1.part".to_owned(),
        format!("../{LIVE}.new-1.part"),
        format!("{LIVE}.new-{}.part", "1".repeat(21)),
    ] {
        let refusal = refused(in_use.judge_part(&part, &sha256));
        assert_eq!(
            refusal.problem(),
            InstanceChangeProblem::CandidateNameInvalid,
            "{part}"
        );
    }

    let refusal = refused(in_use.judge_part(&format!("{LIVE}.new-10.part"), &sha256));
    assert_eq!(
        refusal.problem(),
        InstanceChangeProblem::CandidateUnreadable
    );

    let part = format!("{LIVE}.new-11.part");
    let written = write(&in_use.root.path().join(&part), &value);
    let mut other = written.clone();
    let last = if written.ends_with('0') { "1" } else { "0" };
    other.replace_range(other.len() - 1.., last);
    let refusal = refused(in_use.judge_part(&part, &other));
    assert_eq!(refusal.problem(), InstanceChangeProblem::ConfigChanged);

    let mut not_loopback = in_use.json();
    not_loopback["bind_host"] = json!("192.0.2.1");
    let refusal = refused(in_use.judge(12, &not_loopback));
    assert_eq!(refusal.problem(), InstanceChangeProblem::CandidateInvalid);
}

// (4) An instance's place is its configuration order (the coordinator's ruling). Of A, B and C: B
// moved before A and changed is no one instance's change (`not_single_instance`, `instances`), and
// so is D added between A and B; B removed from between A and C is B's `remove`.
#[test]
fn b1_1a_actingd_an_entry_keeps_its_place_and_an_added_one_is_the_last() {
    let ids = vec![instance_id(), instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), entry(B, ids[1]), entry(C, ids[2])];
    let in_use = in_use_of(ids, entries);

    let mut moved = in_use.json();
    let list = moved["instances"].as_array_mut().expect("the entries");
    list.swap(0, 1);
    list[0]["start_paused"] = json!(true);
    let refusal = refused(in_use.judge(13, &moved));
    assert_eq!(refusal.problem(), InstanceChangeProblem::NotSingleInstance);
    assert_eq!(refusal.keys(), ["instances".to_owned()]);

    let mut between = in_use.json();
    between["instances"]
        .as_array_mut()
        .expect("the entries")
        .insert(1, entry(D, instance_id()));
    let refusal = refused(in_use.judge(14, &between));
    assert_eq!(refusal.problem(), InstanceChangeProblem::NotSingleInstance);
    assert_eq!(refusal.keys(), ["instances".to_owned()]);

    let mut without_b = in_use.json();
    without_b["instances"]
        .as_array_mut()
        .expect("the entries")
        .remove(1);
    let judged = in_use.judge(15, &without_b).expect("B removed");
    assert_eq!(judged.kind, InstanceChangeKind::Remove);
    assert_eq!(judged.instance, Some((B.to_owned(), in_use.ids[1])));
}

// (5) Two entries of one alias, and two of one id, are what a start's registry refuses
// (`candidate_invalid`, caused by `duplicate_instance_alias` and `duplicate_instance_id`). A handset
// added is its add: an Android one's test (7), an iOS one's `hot5_a3`.
#[test]
fn b1_1a_actingd_two_entries_of_one_alias_or_id_are_refused() {
    let in_use = in_use();
    for (ms, duplicate, cause) in [
        (
            17,
            entry(A, instance_id()),
            HostCode::DuplicateInstanceAlias,
        ),
        (18, entry(C, in_use.ids[0]), HostCode::DuplicateInstanceId),
    ] {
        let mut twice = in_use.json();
        twice["instances"]
            .as_array_mut()
            .expect("the entries")
            .push(duplicate);
        let refusal = refused(in_use.judge(ms, &twice));
        assert_eq!(refusal.problem(), InstanceChangeProblem::CandidateInvalid);
        assert_eq!(
            refusal.cause().map(|behind| behind.code().as_str()),
            Some(cause.as_str()),
            "{ms}"
        );
    }
}

/// What a dry run leaves as it was on a running host: the files under the temporary root, the
/// ledger's position and the Runtime's facts.
#[derive(Debug, PartialEq, Eq)]
struct Untouched {
    files: BTreeSet<PathBuf>,
    ledger_position: u64,
    facts: Vec<RuntimeFactRecord>,
}

fn untouched(root: &Path, host: &RuntimeHost) -> Untouched {
    let snapshot = host.runtime_fact_snapshot().expect("the Runtime's facts");
    Untouched {
        files: listing(root),
        ledger_position: snapshot.ledger_position,
        facts: snapshot.records,
    }
}

// (6) The reader and the host together, a dry run sent through the client to a running host. The
// configuration in use holds the fixture A and the emulator D bound by discovery; the host runs it
// with A alone registered (no discovery runs here), so a check that asked the registry which
// instances are bound by discovery would find none. An emulator E added after D, bound by
// discovery and naming `start_emulator` `true` (as `instance add --like` copies it), is E's `add`,
// judged with the candidate's own instances bound by discovery; a fixture C added is C's `add`.
// After each, the files under the temporary root, the ledger's position and the Runtime's facts
// are as they were.
#[test]
fn b1_1a_actingd_the_readers_candidate_passes_the_hosts_checks_on_a_running_host() {
    let root = TempDir::new().expect("tempdir");
    let state_root = root.path().join("state");
    let (a, d) = (instance_id(), instance_id());
    let live = root.path().join(LIVE);
    let in_use_json = file(root.path(), vec![entry(A, a), discovered(D, d, 2)]);
    write(&live, &in_use_json);
    let read_file = config::load(&live).expect("the file reads");
    let read = ReadConfig::of(&read_file);
    let assembly = crate::assemble_configuration(read_file)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let reader = read
        .reassembler(assembly.device_bindings, &assembly.device_groups)
        .expect("a file the start's reader read has a canonical form");
    // The registry of A alone, assembled from a file of A beside no candidate.
    let elsewhere = TempDir::new().expect("tempdir");
    let fixture_only = elsewhere.path().join(LIVE);
    write(&fixture_only, &file(root.path(), vec![entry(A, a)]));
    let registry =
        crate::assemble_configuration(config::load(&fixture_only).expect("the file of A reads"))
            .unwrap_or_else(|error| panic!("the file of A assembles: {}", error.outcome()))
            .provider
            .into_registry()
            .expect("the registry of A");
    let host = RuntimeHost::start(
        RuntimeHostConfig::new(&state_root, b"0123456789abcdef")
            .with_frame_cleaner_held_for_test()
            .with_config_manifest(assembly.manifest)
            .with_instance_reassembler(Arc::new(reader)),
        Arc::new(registry),
    )
    .expect("the host starts");
    let client = RuntimeClient::connect(RuntimeClientConfig::new(
        state_root.as_path(),
        RuntimeChannel::Cli,
        EventActor::Cli,
        EventSource::Cli,
    ))
    .expect("connect a client");

    let e = instance_id();
    let mut emulator = discovered(E, e, 3);
    emulator["start_emulator"] = json!(true);
    emulator["start_paused"] = json!(true);
    let c = instance_id();
    let mut fixture = entry(C, c);
    fixture["start_paused"] = json!(true);
    for (ms, alias, id, added) in [(21, E, e, emulator), (22, C, c, fixture)] {
        let mut candidate = in_use_json.clone();
        candidate["instances"]
            .as_array_mut()
            .expect("the entries")
            .push(added);
        let part = format!("{LIVE}.new-{ms}.part");
        let sha256 = write(&root.path().join(&part), &candidate);
        let before = untouched(root.path(), &host);
        let change = client
            .apply_instance_change(&sha256, Some(part.as_str()), true)
            .unwrap_or_else(|error| panic!("{alias} is answered: {}", error.outcome()));
        assert_eq!(untouched(root.path(), &host), before, "{alias}");
        assert!(change.dry_run);
        assert_eq!(change.config_sha256, sha256);
        assert_eq!(change.kind, InstanceChangeKind::Add, "{alias}");
        assert_eq!(change.instance_alias.as_deref(), Some(alias));
        assert_eq!(change.instance_id, Some(id));
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// `in_use`'s file without its last entry.
fn without_last(in_use: &InUse) -> Value {
    let mut candidate = in_use.json();
    candidate["instances"]
        .as_array_mut()
        .expect("the entries")
        .pop();
    candidate
}

/// `in_use`'s file with `added` the last entry.
fn with_last(in_use: &InUse, added: Value) -> Value {
    let mut candidate = in_use.json();
    candidate["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(added);
    candidate
}

// (7) Workflow #513 B1-H1 (the coordinator's rulings 40, 43 and 44): an Android handset added last
// to A and B, which drive no handset (so their start read no binding file), is its add: while the
// private binding file does not bind it yet (a dry run reads the file as it stands; its row is
// check-config's and the apply's to judge) and once the file binds it, the one row more its own.
#[test]
fn b1_h1_actingd_an_android_handset_added_is_its_add_with_or_without_its_row() {
    let in_use = in_use();
    let added = instance_id();
    let mut phone = handset(C, added);
    phone["start_paused"] = json!(true);
    let candidate = with_last(&in_use, phone);
    for (ms, bound) in [(31, false), (32, true)] {
        if bound {
            bind(in_use.root.path(), vec![row(C, BOUND_AT_UNIX_MS)]);
        }
        let judged = in_use
            .judge(ms, &candidate)
            .unwrap_or_else(|refusal| panic!("bound {bound}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Add, "bound {bound}");
        assert_eq!(
            judged.instance,
            Some((C.to_owned(), added)),
            "bound {bound}"
        );
    }
}

// (8) Workflow #513 B1-H1 (the coordinator's ruling 44): the private binding rows are compared by
// alias outside the added handset's. A and the Android handset D in use, the file binding D and
// already C (a row no instance had at the start): C added is its add while both rows are those in
// use and, since 0.12.197, once C's own is bound again, as nothing that runs is bound by it. D bound
// again and D's row gone are each `unsupported_change`.
#[test]
fn b1_h1_actingd_the_binding_rows_of_the_other_aliases_must_be_those_in_use() {
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), handset(D, ids[1])];
    let in_use = in_use_bound(
        ids,
        entries,
        Some(vec![row(D, BOUND_AT_UNIX_MS), row(C, BOUND_AT_UNIX_MS)]),
    );
    let added = instance_id();
    let candidate = with_last(&in_use, handset(C, added));
    for (ms, bound_at) in [(33, BOUND_AT_UNIX_MS), (35, BOUND_AGAIN_UNIX_MS)] {
        bind(
            in_use.root.path(),
            vec![row(D, BOUND_AT_UNIX_MS), row(C, bound_at)],
        );
        let judged = in_use
            .judge(ms, &candidate)
            .unwrap_or_else(|refusal| panic!("C's row, {ms}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Add);
        assert_eq!(judged.instance, Some((C.to_owned(), added)));
    }

    for (ms, rows) in [
        (
            34,
            vec![row(D, BOUND_AGAIN_UNIX_MS), row(C, BOUND_AT_UNIX_MS)],
        ),
        (36, vec![row(C, BOUND_AT_UNIX_MS)]),
    ] {
        bind(in_use.root.path(), rows);
        let refusal = refused(in_use.judge(ms, &candidate));
        assert_eq!(
            refusal.problem(),
            InstanceChangeProblem::UnsupportedChange,
            "{ms}"
        );
    }
}

// (9) Workflow #513 B1-H1 (the coordinator's ruling 40), since 0.12.197: A and the Android handset D in
// use: D removed is its removal, whether the binding file still holds its row, holds it bound again, or
// holds it no more. The removal of a handset the start bound no device to is a start's alone:
// `unsupported_change` naming it.
#[test]
fn hot5_a1_a_bound_handsets_removal_is_its_removal_whatever_its_row() {
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), handset(D, ids[1])];
    let in_use = in_use_bound(
        ids.clone(),
        entries.clone(),
        Some(vec![row(D, BOUND_AT_UNIX_MS)]),
    );
    let without_d = without_last(&in_use);
    for (ms, rows) in [
        (37, vec![row(D, BOUND_AT_UNIX_MS)]),
        (38, vec![row(D, BOUND_AGAIN_UNIX_MS)]),
        (39, Vec::new()),
    ] {
        bind(in_use.root.path(), rows);
        let judged = in_use
            .judge(ms, &without_d)
            .unwrap_or_else(|refusal| panic!("D removed, {ms}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Remove, "{ms}");
        assert_eq!(judged.instance, Some((D.to_owned(), ids[1])), "{ms}");
    }

    let unbound = in_use_bound(ids, entries, Some(Vec::new()));
    let refusal = refused(unbound.judge(40, &without_last(&unbound)));
    assert_eq!(refusal.problem(), InstanceChangeProblem::UnsupportedChange);
    assert_eq!(refusal.alias(), Some(D));
}

// (10) Workflow #513 B1-H1 fix round 1 (the coordinator's ruling 57): an apply's way on real files.
// A and B in use, which drive no handset; the private binding file binds C, then the file that adds
// C, an Android handset, replaces the configuration (the binding first, as the Lab writes them).
// The reader reads the file as an apply reads it: C's add, registered as a device addressed by its
// bound serial; the host applied it and the reader takes the file in use. Then, against the rows
// and handsets in use now: a fixture E added is its add; C removed is its removal (since 0.12.197); and
// once C's row is bound again, E added is `unsupported_change` naming C among the aliases whose rows
// differ.
#[test]
fn b1_h1_actingd_an_applied_handset_and_its_row_are_in_use_for_the_next_dry_runs() {
    let in_use = in_use();
    bind(in_use.root.path(), vec![row(C, BOUND_AT_UNIX_MS)]);
    let added = instance_id();
    let mut phone = handset(C, added);
    phone["start_paused"] = json!(true);
    let applied = with_last(&in_use, phone);
    let sha256 = write(&in_use.root.path().join(LIVE), &applied);
    let configuration = match in_use.reader.reassemble_configuration(&sha256, &[]) {
        Ok(configuration) => configuration,
        Err(refusal) => panic!("the apply's read: {}", refusal.problem().as_str()),
    };
    assert_eq!(configuration.candidate.kind, InstanceChangeKind::Add);
    assert_eq!(
        configuration.candidate.instance,
        Some((C.to_owned(), added))
    );
    let Some(AddedInstance::Registered(spec)) = configuration.added else {
        panic!("C is registered as its entry is");
    };
    let InstanceMode::Real(registration) = spec.mode() else {
        panic!("C is a device");
    };
    assert_eq!(
        registration.input_target().adb_arg(),
        format!("{SERIAL}-{C}"),
        "C is addressed by its bound serial"
    );
    assert!(in_use.reader.adopt(&sha256), "the applied file is in use");

    let e = instance_id();
    let mut fixture = entry(E, e);
    fixture["start_paused"] = json!(true);
    let mut with_e = applied.clone();
    with_e["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(fixture);
    let judged = in_use
        .judge(41, &with_e)
        .unwrap_or_else(|refusal| panic!("E added: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Add);
    assert_eq!(judged.instance, Some((E.to_owned(), e)));

    let mut without_c = applied;
    without_c["instances"]
        .as_array_mut()
        .expect("the entries")
        .pop();
    let judged = in_use
        .judge(42, &without_c)
        .unwrap_or_else(|refusal| panic!("C removed: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Remove);
    assert_eq!(judged.instance, Some((C.to_owned(), added)));

    bind(in_use.root.path(), vec![row(C, BOUND_AGAIN_UNIX_MS)]);
    let refusal = refused(in_use.judge(43, &with_e));
    assert_eq!(refusal.problem(), InstanceChangeProblem::UnsupportedChange);
    assert_eq!(refusal.aliases(), [C.to_owned()]);
}

// ---- Workflow #437 AG-1 (the coordinator's rulings of 12-05, 6a, 7 and, fix round 1, 16) ----

/// Workflow #437 AG-1: the device group the members of these tests name.
const GROUP: &str = "device.b1-ag1";

/// Workflow #437 AG-1: `entry` naming the device group [`GROUP`].
fn in_group(mut entry: Value) -> Value {
    entry["device_group"] = json!(GROUP);
    entry
}

/// Workflow #437 AG-1: the private row of the Android handset `alias` on the one made-up serial the
/// group's members share.
fn member_row(alias: &str) -> Value {
    json!({
        "alias": alias,
        "serial": format!("{SERIAL}-ag1"),
        "bound_at_unix_ms": BOUND_AT_UNIX_MS,
        "bound_via": "cli"
    })
}

/// Workflow #437 AG-1: the private row of the iOS handset `alias` on one made-up phone key.
fn ios_member_row(alias: &str) -> Value {
    json!({
        "alias": alias,
        "system": "ios",
        "device_key": format!("sha256:{}", "c3".repeat(32)),
        "bound_at_unix_ms": BOUND_AT_UNIX_MS,
        "bound_via": "cli"
    })
}

/// Workflow #437 AG-1: `refusal` is `unsupported_change` naming the added or removed instance `alias`,
/// its entry's `device_group` and the group's other members `members`.
#[track_caller]
fn assert_group_restarts(
    refusal: &InstanceChangeRefusal,
    alias: &str,
    members: &[&str],
    case: &str,
) {
    assert_eq!(
        refusal.problem(),
        InstanceChangeProblem::UnsupportedChange,
        "{case}"
    );
    assert_eq!(refusal.alias(), Some(alias), "{case}");
    assert_eq!(
        refusal.keys(),
        [format!("instances[{alias}].device_group")],
        "{case}"
    );
    assert_eq!(
        refusal.aliases().to_vec(),
        members
            .iter()
            .map(|member| (*member).to_owned())
            .collect::<Vec<_>>(),
        "{case}"
    );
}

/// Workflow #437 AG-1: the apply of `candidate` on `in_use`'s file, the private file holding `rows`
/// first (the Lab swaps the binding file before the configuration): its refusal.
fn refused_apply(in_use: &InUse, candidate: &Value, rows: Vec<Value>) -> InstanceChangeRefusal {
    bind(in_use.root.path(), rows);
    let sha256 = write(&in_use.root.path().join(LIVE), candidate);
    match in_use.reader.reassemble_configuration(&sha256, &[]) {
        Ok(configuration) => panic!(
            "the apply is refused, not {:?}",
            configuration.candidate.kind
        ),
        Err(refusal) => refusal,
    }
}

/// The handset `alias` of `id` on the phone of the device group [`GROUP`], of `system`: an application
/// and a startup package of its own, no idle action.
fn phone_of(system: DeviceSystem, alias: &str, id: InstanceId) -> Value {
    if system == DeviceSystem::Android {
        return phone_member(alias, id);
    }
    let mut member = in_group(ios_handset(alias, id));
    member["application_id"] = json!(format!("com.example.fixture.{}", &alias[alias.len() - 1..]));
    member["startup_package"] = json!({"package": format!("{alias}-startup.zip")});
    member["idle"] = json!({"action": "none"});
    member
}

/// The private row of `alias` on the phone of the group, of `system`.
fn phone_row(system: DeviceSystem, alias: &str) -> Value {
    if system == DeviceSystem::Android {
        member_row(alias)
    } else {
        ios_member_row(alias)
    }
}

// hot5_a2 (in place of `ag1_a1` and `ag1_a3`; the coordinator's ruling 6a gave way in 0.12.197): A, a
// fixture, and the handset D, alone in its group and bound, are in use; the handset E is added last in
// D's group, on one Android phone and on one iOS phone. With a new instance id larger than D's it is
// E's add in the dry run, whose private file does not bind E yet, and in the apply, whose file binds
// both, E registered and keyed to D's device; an apply whose file does not bind E is what a start of it
// refuses (`candidate_invalid`, `device_group_config_invalid` its cause). With an id smaller than D's,
// which would key D anew, the dry run and the apply are both `other_instances_affected` naming E, its
// entry's `instance_id` and D, so that an add under a new id is tried and no restart is taken.
#[test]
fn hot5_a2_a_handset_joins_its_phones_group_under_a_larger_id_alone() {
    let mut pair = [instance_id(), instance_id()];
    pair.sort();
    let [small, large] = pair;
    for system in [DeviceSystem::Android, DeviceSystem::Ios] {
        let case = system.as_str();
        let entries = |id| vec![entry(A, instance_id()), phone_of(system, D, id)];
        let rows = || vec![phone_row(system, D), phone_row(system, E)];
        let joined = |id| {
            let mut phone = phone_of(system, E, id);
            phone["start_paused"] = json!(true);
            phone
        };

        let in_use = in_use_bound(
            vec![small],
            entries(small),
            Some(vec![phone_row(system, D)]),
        );
        let candidate = with_last(&in_use, joined(large));
        let judged = in_use
            .judge(51, &candidate)
            .unwrap_or_else(|refusal| panic!("{case}, E joins: {refusal:?}"));
        assert_eq!(judged.kind, InstanceChangeKind::Add, "{case}");
        assert_eq!(judged.instance, Some((E.to_owned(), large)), "{case}");
        let unbound = refused_apply(&in_use, &candidate, vec![phone_row(system, D)]);
        assert_eq!(
            unbound.problem(),
            InstanceChangeProblem::CandidateInvalid,
            "{case}"
        );
        assert_eq!(
            unbound.cause().map(|cause| cause.code().as_str()),
            Some(ActingdCode::DeviceGroupConfigInvalid.as_str()),
            "{case}"
        );
        bind(in_use.root.path(), rows());
        let sha256 = write(&in_use.root.path().join(LIVE), &candidate);
        let applied = match in_use.reader.reassemble_configuration(&sha256, &[]) {
            Ok(applied) => applied,
            Err(refusal) => panic!("{case}, the apply: {refusal:?}"),
        };
        assert_eq!(applied.candidate.kind, InstanceChangeKind::Add, "{case}");
        assert!(
            matches!(applied.added, Some(AddedInstance::Registered(_))),
            "{case}"
        );

        let in_use = in_use_bound(
            vec![large],
            entries(large),
            Some(vec![phone_row(system, D)]),
        );
        let candidate = with_last(&in_use, joined(small));
        for refusal in [
            refused(in_use.judge(52, &candidate)),
            refused_apply(&in_use, &candidate, rows()),
        ] {
            assert_eq!(
                refusal.problem(),
                InstanceChangeProblem::OtherInstancesAffected,
                "{case}"
            );
            assert_eq!(refusal.alias(), Some(E), "{case}");
            assert_eq!(
                refusal.keys(),
                [format!("instances[{E}].instance_id")],
                "{case}"
            );
            assert_eq!(refusal.aliases(), [D.to_owned()], "{case}");
        }
    }
}

// hot5_a3: an iOS handset C added to A and B, which drive no handset, is its add as an Android one is
// (test (7)), while the private binding file does not bind it yet and once it does.
#[test]
fn hot5_a3_an_ios_handset_added_is_its_add_with_or_without_its_row() {
    let in_use = in_use();
    let added = instance_id();
    let mut phone = ios_handset(C, added);
    phone["start_paused"] = json!(true);
    let candidate = with_last(&in_use, phone);
    for (ms, bound) in [(16, false), (19, true)] {
        if bound {
            bind(in_use.root.path(), vec![ios_member_row(C)]);
        }
        let judged = in_use
            .judge(ms, &candidate)
            .unwrap_or_else(|refusal| panic!("bound {bound}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Add, "bound {bound}");
        assert_eq!(
            judged.instance,
            Some((C.to_owned(), added)),
            "bound {bound}"
        );
    }
}

// hot5_a4: the phone of D and E beside the emulator A, D's id the smaller. E removed is its removal: in
// the dry run, whose private file still holds E's row (a start would refuse a row of no handset on a
// device others have), and in the apply, whose file does not; an apply whose file still holds it is
// what a start refuses (`candidate_invalid`). D removed, whose id keys E too, takes the restart path:
// `unsupported_change` naming D, its entry's `device_group` and E, in the dry run and in the apply.
#[test]
fn hot5_a4_a_member_leaves_its_phone_unless_the_others_are_keyed_by_its_id() {
    let mut pair = [instance_id(), instance_id()];
    pair.sort();
    let [small, large] = pair;
    let ids = vec![instance_id(), small, large];
    let entries = vec![
        discovered(A, ids[0], 2),
        phone_member(D, small),
        phone_member(E, large),
    ];
    let in_use = in_use_bound(ids, entries, Some(vec![member_row(D), member_row(E)]));
    let without_e = without_last(&in_use);
    let judged = in_use
        .judge(57, &without_e)
        .unwrap_or_else(|refusal| panic!("E leaves: {refusal:?}"));
    assert_eq!(judged.kind, InstanceChangeKind::Remove);
    assert_eq!(judged.instance, Some((E.to_owned(), large)));
    let left = refused_apply(&in_use, &without_e, vec![member_row(D), member_row(E)]);
    assert_eq!(left.problem(), InstanceChangeProblem::CandidateInvalid);
    bind(in_use.root.path(), vec![member_row(D)]);
    let judged = read_as_applied(&in_use, &without_e)
        .unwrap_or_else(|refusal| panic!("E left: {refusal:?}"));
    assert_eq!(judged.kind, InstanceChangeKind::Remove);

    bind(in_use.root.path(), vec![member_row(D), member_row(E)]);
    let mut without_d = in_use.json();
    without_d["instances"]
        .as_array_mut()
        .expect("the entries")
        .remove(1);
    let dry_run = refused(in_use.judge(58, &without_d));
    assert_group_restarts(&dry_run, D, &[E], "the dry run");
    let apply = refused_apply(&in_use, &without_d, vec![member_row(E)]);
    assert_group_restarts(&apply, D, &[E], "the apply");
}

// hot5_a5: on real files, as an apply goes: E removed from the phone of D and E and the file taken in
// use, then E added again under a new id, larger, its row bound anew: its removal, then its add, in the
// dry run and in the apply alike, against the rows in use each time.
#[test]
fn hot5_a5_a_member_removed_is_added_again_on_the_same_phone() {
    let mut three = [instance_id(), instance_id(), instance_id()];
    three.sort();
    let [d, e, again] = three;
    let entries = vec![
        entry(A, instance_id()),
        phone_member(D, d),
        phone_member(E, e),
    ];
    let in_use = in_use_bound(
        vec![d, e],
        entries,
        Some(vec![member_row(D), member_row(E)]),
    );
    let without_e = without_last(&in_use);
    bind(in_use.root.path(), vec![member_row(D)]);
    let removed = read_as_applied(&in_use, &without_e)
        .unwrap_or_else(|refusal| panic!("E removed: {refusal:?}"));
    assert_eq!(removed.kind, InstanceChangeKind::Remove);
    assert!(
        in_use.reader.adopt(&removed.config_sha256),
        "the applied file is in use"
    );

    let mut with_e = without_e;
    let mut phone = phone_member(E, again);
    phone["start_paused"] = json!(true);
    with_e["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(phone);
    let judged = in_use
        .judge(59, &with_e)
        .unwrap_or_else(|refusal| panic!("E again, the dry run: {refusal:?}"));
    assert_eq!(judged.kind, InstanceChangeKind::Add);
    assert_eq!(judged.instance, Some((E.to_owned(), again)));
    let mut bound_again = member_row(E);
    bound_again["bound_at_unix_ms"] = json!(BOUND_AGAIN_UNIX_MS);
    bind(in_use.root.path(), vec![member_row(D), bound_again]);
    let sha256 = write(&in_use.root.path().join(LIVE), &with_e);
    match in_use.reader.reassemble_configuration(&sha256, &[]) {
        Ok(applied) => assert_eq!(applied.candidate.instance, Some((E.to_owned(), again))),
        Err(refusal) => panic!("E again, the apply: {refusal:?}"),
    }
}

// ag1_a2 (the coordinator's ruling 7): the first member of a group, alone in it, is an instance added
// as any other: the Android handset D added last to A and B in a group no entry names yet is its
// add, while the private file does not bind it yet and once it does.
#[test]
fn ag1_a2_the_first_member_of_a_group_is_added_as_any_instance() {
    let in_use = in_use();
    let added = instance_id();
    let mut phone = in_group(handset(D, added));
    phone["start_paused"] = json!(true);
    let candidate = with_last(&in_use, phone);
    for (ms, bound) in [(52, false), (53, true)] {
        if bound {
            bind(in_use.root.path(), vec![member_row(D)]);
        }
        let judged = in_use
            .judge(ms, &candidate)
            .unwrap_or_else(|refusal| panic!("bound {bound}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Add, "bound {bound}");
        assert_eq!(
            judged.instance,
            Some((D.to_owned(), added)),
            "bound {bound}"
        );
    }
}

// ag1_a4 (fix round 1, the coordinator's ruling 16): A, a fixture, and the Android handset D, alone
// in its group and bound, are in use; the Android handset E added last in D's group beside another
// difference (a top-level key, and A's entry changed) is no one instance's change, which takes the
// restart path: `not_single_instance`, in the dry run, whose private file does not bind E yet (its
// assembly, left to that file alone, would answer `device_mismatch`), and in the apply, whose file
// binds E to D's serial.
#[test]
fn ag1_a4_a_member_added_beside_another_difference_still_takes_the_restart_path() {
    let member_id = instance_id();
    let entries = vec![entry(A, instance_id()), phone_member(D, member_id)];
    let in_use = in_use_bound(vec![member_id], entries, Some(vec![member_row(D)]));
    let mut phone = phone_member(E, instance_id());
    phone["start_paused"] = json!(true);
    let with_e = with_last(&in_use, phone);
    let mut top = with_e.clone();
    top["frame_retention_dedup_lab"] = json!(true);
    let mut changed = with_e;
    changed["instances"][0]["start_paused"] = json!(true);
    for (ms, case, candidate) in [
        (55, "a top-level key", top),
        (56, "another entry changed", changed),
    ] {
        bind(in_use.root.path(), vec![member_row(D)]);
        let dry_run = refused(in_use.judge(ms, &candidate));
        let apply = refused_apply(&in_use, &candidate, vec![member_row(D), member_row(E)]);
        for (way, refusal) in [("the dry run", dry_run), ("the apply", apply)] {
            assert_eq!(
                refusal.problem(),
                InstanceChangeProblem::NotSingleInstance,
                "{case}, {way}"
            );
        }
    }
}

// ---- Workflow #515 CATALOG-PREFLIGHT fix round 1 (the review of its first round) ----

/// Workflow #515 CATALOG-PREFLIGHT fix round 1: the game and server A and B are bound to, the one
/// C is bound to, and the host every row names.
const GAME: &str = "b1_1a.game";
const SERVER: &str = "b1_1a.server";
const GAME_C: &str = "b1_1a.game.c";
const SERVER_C: &str = "b1_1a.server.c";
const HOST: &str = "b1_1a.host";

/// Workflow #515 CATALOG-PREFLIGHT fix round 1: the `policy.facts.instances` row of `alias`, bound
/// to `game` and `server` on [`HOST`].
fn policy_row(alias: &str, game: &str, server: &str) -> Value {
    json!({
        "instance_id": alias,
        "server_id": server,
        "game_id": game,
        "host_id": HOST,
        "available": true,
        "capability_operation_ids": ["operation.neutral"],
        "preferred_task_ids": []
    })
}

/// The section `policy` without a catalog whose instances are bound as `rows` say.
fn policy_of(rows: Vec<Value>) -> Value {
    json!({
        "facts": {
            "ledger_position": 0,
            "fact_snapshot_id": "b1_1a",
            "facts": [],
            "outcomes": [],
            "tasks": [],
            "instances": rows
        },
        "resources": {
            "pools": [],
            "hosts": [{
                "host_id": HOST,
                "cpu_available_milli": 1000,
                "gpu_available_milli": 1000,
                "io_available_milli": 1000
            }]
        }
    })
}

// catalog_preflight_515_actingd (the review's "not covered": `added_binding`, which the host's dry
// run of an instance added composes the scheduler workbench's rules with, was only ever written by
// hand). A and B in use in composer mode (a `policy` without a catalog, both rows bound to one game
// and server, and the standard-pack root): C added last with its row bound to another game and
// server is C's add, and the candidate names C's game and server as the file's row gives them; B
// changed is B's change and names none.
#[test]
fn catalog_preflight_515_actingd_an_added_instances_game_and_server_are_read_from_its_row() {
    let root = TempDir::new().expect("tempdir");
    fs::create_dir_all(root.path().join("packages")).expect("the standard-pack root");
    let ids = vec![instance_id(), instance_id()];
    let mut json = file(root.path(), vec![entry(A, ids[0]), entry(B, ids[1])]);
    json["standard_packs"] = json!({"root": "packages"});
    json["policy"] = policy_of(vec![
        policy_row(A, GAME, SERVER),
        policy_row(B, GAME, SERVER),
    ]);
    let in_use = in_use_written(root, ids, json);

    let added = instance_id();
    let mut candidate = with_last(&in_use, entry(C, added));
    candidate["policy"]["facts"]["instances"]
        .as_array_mut()
        .expect("the rows")
        .push(policy_row(C, GAME_C, SERVER_C));
    let judged = in_use
        .judge(61, &candidate)
        .unwrap_or_else(|refusal| panic!("C added: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Add);
    assert_eq!(judged.instance, Some((C.to_owned(), added)));
    assert_eq!(
        judged.added_binding,
        Some((GAME_C.to_owned(), SERVER_C.to_owned()))
    );

    let mut changed = in_use.json();
    changed["instances"][1]["start_paused"] = json!(true);
    let judged = in_use
        .judge(62, &changed)
        .unwrap_or_else(|refusal| panic!("B changed: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Change);
    assert_eq!(judged.added_binding, None);
}

// ---- Workflow #501 E1 (a file that changes the external runners alone) ----

/// Workflow #501 E1: `value` with its section `external_runners` naming one runner, whose program is
/// a new file under `root`.
fn with_runner(root: &Path, value: &Value) -> Value {
    let program = root.join("neutral-runner.bin");
    fs::write(&program, b"no program").expect("the program's file");
    let mut value = value.clone();
    value["external_runners"] = json!({
        "neutral_one": {"program": program, "max_ms": 1000, "device_access": "lent"}
    });
    value
}

// e1_a4: A and the bound Android handset D in use, D bound again since. A fixture E added is
// `unsupported_change` naming D, as before, while a runner added is the external runners' change (no
// instance, the runner's path), in a dry run and in an apply's read alike. Once that file is taken in
// use, a fixture E added to it is still `unsupported_change` naming D: the rows in use are the
// start's, not those the runners' file was read beside. With D's row back as the start read it, E is
// its add against the file with the runner, which is the canonical form in use.
#[test]
fn e1_a4_a_row_bound_since_the_start_does_not_refuse_the_runners_and_is_not_taken_with_them() {
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), handset(D, ids[1])];
    let in_use = in_use_bound(ids, entries, Some(vec![row(D, BOUND_AT_UNIX_MS)]));
    bind(in_use.root.path(), vec![row(D, BOUND_AGAIN_UNIX_MS)]);
    let with_e = |value: &Value| {
        let mut value = value.clone();
        value["instances"]
            .as_array_mut()
            .expect("the entries")
            .push(entry(E, instance_id()));
        value
    };
    let names_d = |judged: Result<ReassembledCandidate, InstanceChangeRefusal>| {
        let refusal = refused(judged);
        assert_eq!(refusal.problem(), InstanceChangeProblem::UnsupportedChange);
        assert_eq!(refusal.aliases(), [D.to_owned()]);
    };
    names_d(in_use.judge(71, &with_e(&in_use.json())));

    let runners = with_runner(in_use.root.path(), &in_use.json());
    let judged = in_use
        .judge(72, &runners)
        .unwrap_or_else(|refusal| panic!("the runner added: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::ExternalRunners);
    assert_eq!(judged.instance, None);
    assert_eq!(judged.changed_members, ["external_runners.neutral_one"]);

    let sha256 = write(&in_use.root.path().join(LIVE), &runners);
    let configuration = match in_use.reader.reassemble_configuration(&sha256, &[]) {
        Ok(configuration) => configuration,
        Err(refusal) => panic!("the apply's read: {}", refusal.problem().as_str()),
    };
    assert_eq!(
        configuration.candidate.kind,
        InstanceChangeKind::ExternalRunners
    );
    assert_eq!(configuration.candidate.instance, None);
    assert_eq!(
        configuration.candidate.changed_members,
        judged.changed_members
    );
    assert!(configuration.added.is_none(), "no instance is registered");
    assert!(in_use.reader.adopt(&sha256), "the applied file is in use");

    names_d(in_use.judge(73, &with_e(&runners)));
    bind(in_use.root.path(), vec![row(D, BOUND_AT_UNIX_MS)]);
    let judged = in_use
        .judge(74, &with_e(&runners))
        .unwrap_or_else(|refusal| panic!("E added: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Add);
}

// ---- Workflow #513 B1-4 (one instance's entry changed) ----

/// Workflow #513 B1-4: `in_use`'s file with `members` of its entry at `at` set.
fn with_members(in_use: &InUse, at: usize, members: &[(&str, Value)]) -> Value {
    let mut candidate = in_use.json();
    for (member, value) in members {
        candidate["instances"][at][*member] = value.clone();
    }
    candidate
}

// b1_4_a (contracts/runtime-interface.md, "A change of an entry"): A, a fixture, and the emulator D
// bound by discovery are in use, each with its row of the policy. Each member of D's entry a running
// Runtime does not take (`instance_id`, `device_group`) changed alone and both beside ones it takes (a
// backend among them since hot slice 4, the emulator's number since 0.12.200), and D's row of the
// policy, alone and beside such a one, are `unsupported_change` naming D and exactly those members by
// path, so the file takes the restart path.
#[test]
fn b1_4_a_the_members_only_a_restart_takes_are_named_by_path() {
    let root = TempDir::new().expect("tempdir");
    fs::create_dir_all(root.path().join("packages")).expect("the standard-pack root");
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), discovered(D, ids[1], 2)];
    let mut json = file(root.path(), entries);
    json["standard_packs"] = json!({"root": "packages"});
    json["policy"] = policy_of(vec![
        policy_row(A, GAME, SERVER),
        policy_row(D, GAME, SERVER),
    ]);
    let in_use = in_use_written(root, ids, json);
    let path = |member: &str| format!("instances[{D}].{member}");
    let index = ("instance_index", json!(3));
    let clone = ("nemu_app_index", json!(0));
    let id = ("instance_id", json!(instance_id()));
    let group = ("device_group", json!(GROUP));
    let capture = ("capture_backend", json!("nemu_ipc"));
    let taken = ("stuck_recovery", json!(false));
    let row = "policy.facts.instances".to_owned();
    for (ms, members, row_changed, named) in [
        (81, vec![id.clone()], false, vec![path("instance_id")]),
        (82, vec![group.clone()], false, vec![path("device_group")]),
        (
            83,
            vec![capture, index.clone(), group.clone()],
            false,
            vec![path("device_group")],
        ),
        (
            84,
            vec![taken, clone, id, group],
            false,
            vec![path("device_group"), path("instance_id")],
        ),
        (85, Vec::new(), true, vec![row.clone()]),
        (89, vec![index], true, vec![row]),
    ] {
        let mut candidate = with_members(&in_use, 1, &members);
        if row_changed {
            candidate["policy"]["facts"]["instances"][1]["server_id"] = json!(SERVER_C);
        }
        let refusal = refused(in_use.judge(ms, &candidate));
        assert_eq!(
            refusal.problem(),
            InstanceChangeProblem::UnsupportedChange,
            "{ms}"
        );
        assert_eq!(refusal.alias(), Some(D), "{ms}");
        assert_eq!(refusal.keys(), named, "{ms}");
    }
}

// renumber_a (since 0.12.200, Workflow #513, an emulator renumbered; the coordinator's rulings of
// 12-28): of the fixture A, the emulator D bound by its number and the emulator E bound by its name, D's
// number, the number of its application's clone, its number given up for a name, two of them, and one
// beside the two backends and a member taken in place are D's change in exactly those members, and so is
// E's other name E's; in a dry run and in an apply's read alike, which hands the host the registration
// the entry gives, to be completed from a discovery. Each needs the instance quiet. A change of D that
// says nothing of its emulator hands none. Goes red when such a file takes the restart, and when the
// host is given no registration to put in the place of the one it has.
#[test]
fn renumber_a_which_emulator_an_entry_is_is_its_change() {
    let ids = vec![instance_id(), instance_id(), instance_id()];
    let mut by_name = discovered(E, ids[2], 0);
    let members = by_name.as_object_mut().expect("E's entry");
    members.remove("instance_index");
    members.insert("instance_name".to_owned(), json!("neutral-e"));
    let entries = vec![entry(A, ids[0]), discovered(D, ids[1], 2), by_name];
    let in_use = in_use_of(ids, entries);
    let index = ("instance_index", json!(3));
    let clone = ("nemu_app_index", json!(0));
    let named = ("instance_name", json!("neutral-d"));
    let touch = ("touch_backend", json!("maatouch"));
    let capture = ("capture_backend", json!("scrcpy"));
    let taken = ("stuck_recovery", json!(false));
    for (ms, at, set, changed, registers) in [
        (111, 1, vec![index.clone()], vec!["instance_index"], true),
        (112, 1, vec![clone.clone()], vec!["nemu_app_index"], true),
        (
            113,
            1,
            vec![named.clone()],
            vec!["instance_index", "instance_name"],
            true,
        ),
        (
            114,
            1,
            vec![index.clone(), clone],
            vec!["instance_index", "nemu_app_index"],
            true,
        ),
        (
            115,
            1,
            vec![index, touch.clone(), capture, taken],
            vec![
                "capture_backend",
                "instance_index",
                "stuck_recovery",
                "touch_backend",
            ],
            true,
        ),
        (116, 2, vec![named], vec!["instance_name"], true),
        (117, 1, vec![touch], vec!["touch_backend"], false),
    ] {
        let mut candidate = with_members(&in_use, at, &set);
        let entry = candidate["instances"][at]
            .as_object_mut()
            .expect("the entry");
        if entry.contains_key("instance_name") {
            entry.remove("instance_index");
        }
        let instance = Some(([A, D, E][at].to_owned(), in_use.ids[at]));
        let judged = in_use
            .judge(ms, &candidate)
            .unwrap_or_else(|refusal| panic!("{ms}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Change, "{ms}");
        assert_eq!(judged.instance, instance, "{ms}");
        assert_eq!(judged.changed_members, changed, "{ms}");

        let sha256 = write(&in_use.root.path().join(LIVE), &candidate);
        let configuration = match in_use.reader.reassemble_configuration(&sha256, &[]) {
            Ok(configuration) => configuration,
            Err(refusal) => panic!("{ms}: the apply's read: {}", refusal.problem().as_str()),
        };
        assert_eq!(configuration.candidate.instance, instance, "{ms}");
        assert_eq!(configuration.candidate.changed_members, changed, "{ms}");
        assert_eq!(configuration.application_id, None, "{ms}");
        assert_eq!(
            matches!(configuration.added, Some(AddedInstance::Deferred(_))),
            registers,
            "{ms}"
        );
        assert_eq!(configuration.added.is_some(), registers, "{ms}");
    }
    for member in actingcommand_contract::EMULATOR_MEMBERS {
        assert_eq!(
            instance_member_change(member),
            Some(InstanceMemberChange::Quiet),
            "{member}"
        );
        assert_eq!(handset_member_change(member), None, "{member}");
    }
}

// b1_4_b: of the same two, D's `application_id` changed is D's change, in a dry run and in an apply's
// read alike, and the apply hands the host the application the file names; a change that leaves the
// application as it is hands none. Each names the members that differ and whether the instance is to
// be quiet for it.
#[test]
fn b1_4_b_a_changed_application_is_handed_over_and_no_other_change_hands_one() {
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), discovered(D, ids[1], 2)];
    let in_use = in_use_of(ids, entries);
    let changed = "com.example.changed";
    for (ms, members, application) in [
        (86, vec![("stuck_recovery", json!(false))], None),
        (87, vec![("application_id", json!(changed))], Some(changed)),
    ] {
        let candidate = with_members(&in_use, 1, &members);
        let named = members
            .iter()
            .map(|(member, _)| *member)
            .collect::<Vec<_>>();
        let judged = in_use
            .judge(ms, &candidate)
            .unwrap_or_else(|refusal| panic!("{ms}: {}", refusal.problem().as_str()));
        assert_eq!(judged.kind, InstanceChangeKind::Change, "{ms}");
        assert_eq!(judged.instance, Some((D.to_owned(), in_use.ids[1])), "{ms}");
        assert_eq!(judged.changed_members, named, "{ms}");
        let sha256 = write(&in_use.root.path().join(LIVE), &candidate);
        let configuration = match in_use.reader.reassemble_configuration(&sha256, &[]) {
            Ok(configuration) => configuration,
            Err(refusal) => panic!("{ms}: the apply's read: {}", refusal.problem().as_str()),
        };
        assert_eq!(configuration.candidate.changed_members, named, "{ms}");
        assert_eq!(configuration.application_id.as_deref(), application, "{ms}");
        assert!(
            configuration.added.is_none(),
            "{ms}: no instance is registered"
        );
    }
}

// hot4_a (Workflow #513 hot slice 4, since 0.12.197; the coordinator's ruling of 12-27): of the same two,
// D's touch backend, its capture backend and both at once are D's change in exactly those members, in a
// dry run and in an apply's read alike, which D must be quiet for and which hands the host no
// application and no registration; the file's rows of D name the new backends. A file a start refuses,
// Nemu touch without Nemu capture beside it, is `candidate_invalid`, the start's refusal its cause. Goes
// red when a changed backend takes the restart.
#[test]
fn hot4_a_the_two_backends_of_an_entry_are_its_change() {
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), discovered(D, ids[1], 2)];
    let in_use = in_use_of(ids, entries);
    let touch = ("touch_backend", json!("maatouch"));
    let capture = ("capture_backend", json!("scrcpy"));
    for (ms, members, named) in [
        (91, vec![touch.clone()], vec!["touch_backend"]),
        (92, vec![capture.clone()], vec!["capture_backend"]),
        (
            93,
            vec![touch, capture],
            vec!["capture_backend", "touch_backend"],
        ),
    ] {
        let candidate = with_members(&in_use, 1, &members);
        for judged in [
            in_use.judge(ms, &candidate),
            read_as_applied(&in_use, &candidate),
        ] {
            let judged = judged
                .unwrap_or_else(|refusal| panic!("{named:?}: {}", refusal.problem().as_str()));
            assert_eq!(judged.kind, InstanceChangeKind::Change, "{named:?}");
            assert_eq!(judged.instance, Some((D.to_owned(), in_use.ids[1])));
            assert_eq!(judged.changed_members, named);
            for (member, value) in &members {
                let key = format!("instance.{}.{member}", id_text(in_use.ids[1]));
                let row = judged
                    .manifest
                    .parameters
                    .iter()
                    .find(|row| row.key == key)
                    .unwrap_or_else(|| panic!("no row {key}"));
                let named = value.as_str().expect("a backend's name");
                assert_eq!(row.value, FactScalar::String(named.to_owned()), "{key}");
            }
        }
        for member in named {
            assert_eq!(
                instance_member_change(member),
                Some(InstanceMemberChange::Quiet),
                "{member}"
            );
        }
    }

    let unpaired = with_members(&in_use, 1, &[("touch_backend", json!("nemu_ipc"))]);
    let refusal = refused(in_use.judge(94, &unpaired));
    assert_eq!(refusal.problem(), InstanceChangeProblem::CandidateInvalid);
    assert_eq!(
        refusal.cause().map(|behind| behind.code().as_str()),
        Some(HostCode::NemuInputRequiresPairedCapture.as_str())
    );
}

// ---- Since 0.12.196 (a bound handset's entry changed; the coordinator's ruling of 12-27) ----

/// The Android handset `alias` of `id` as an entry of a phone of several applications is: a member of
/// the phone's group with an application, a startup package and no idle action of its own.
fn phone_member(alias: &str, id: InstanceId) -> Value {
    let mut member = in_group(handset(alias, id));
    member["application_id"] = json!(format!("com.example.{alias}"));
    member["startup_package"] = json!({"package": format!("{alias}-startup.zip")});
    member["idle"] = json!({"action": "none"});
    member
}

/// The emulator A, bound by discovery, and the members D and E of one phone in use, both bound to it.
fn phone_in_use() -> InUse {
    let ids = vec![instance_id(), instance_id(), instance_id()];
    let entries = vec![
        discovered(A, ids[0], 2),
        phone_member(D, ids[1]),
        phone_member(E, ids[2]),
    ];
    in_use_bound(ids, entries, Some(vec![member_row(D), member_row(E)]))
}

/// `candidate` read as an apply reads the configuration file it replaces.
fn read_as_applied(
    in_use: &InUse,
    candidate: &Value,
) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
    let sha256 = write(&in_use.root.path().join(LIVE), candidate);
    in_use
        .reader
        .reassemble_configuration(&sha256, &[])
        .map(|configuration| {
            assert!(configuration.added.is_none(), "no instance is registered");
            assert_eq!(configuration.application_id, None);
            configuration.candidate
        })
}

/// `candidate`, whose only difference is in the entry of `in_use`'s D (at 1), is `unsupported_change`
/// naming D and `members` of its entry, in the dry run `ms` and in an apply's read alike.
#[track_caller]
fn assert_takes_the_restart(in_use: &InUse, ms: u64, candidate: &Value, members: &[&str]) {
    let keys = members
        .iter()
        .map(|member| format!("instances[{D}].{member}"))
        .collect::<Vec<_>>();
    for judged in [
        in_use.judge(ms, candidate),
        read_as_applied(in_use, candidate),
    ] {
        let refusal = refused(judged);
        assert_eq!(
            refusal.problem(),
            InstanceChangeProblem::UnsupportedChange,
            "{members:?}"
        );
        assert_eq!(refusal.alias(), Some(D), "{members:?}");
        assert_eq!(refusal.keys(), keys, "{members:?}");
    }
}

// hot3_a: on the phone of D and E beside the emulator A, each of the fifteen members a running Runtime
// takes of a handset's entry (its two backends since hot slice 4), changed alone on D: D's change in that
// member alone, in a dry run and in an apply's read alike, the two packages and the two backends the ones
// it takes on a quiet instance. `start_emulator` named
// `true`, which no handset may name, is refused as a start refuses it. Goes red when a member takes the
// restart, and when a handset may name what it could not.
#[test]
fn hot3_a_a_bound_handsets_entry_is_its_change_in_each_member_taken_so() {
    let in_use = phone_in_use();
    let resources = crate::gate_382_a4::package_directory(in_use.root.path(), "hot3-resources");
    let taken = [
        (
            "display_layout",
            json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"}),
        ),
        ("display_safe_area", json!({"model": "neutral.model"})),
        ("execution", json!({"template_allowance_milli": 10})),
        ("idle", json!({"action": "none", "min_gap_ms": 3_600_000})),
        ("recovery_ladder_profile", json!("handset")),
        ("resource_package", json!(resources)),
        ("scheduling", json!({"no_progress": {"enabled": false}})),
        ("start_emulator", json!(false)),
        ("start_paused", json!(false)),
        ("stuck_recovery", json!(false)),
        ("stuck_recovery_cooldown_secs", json!(300)),
        (
            "recognition_package",
            json!({"package": "hot3-recognition"}),
        ),
        ("startup_package", json!({"package": "hot3-startup.zip"})),
        ("touch_backend", json!("acipb")),
        ("capture_backend", json!("acipb")),
    ];
    for (ms, (member, value)) in (101_u64..).zip(taken) {
        let candidate = with_members(&in_use, 1, &[(member, value)]);
        for judged in [
            in_use.judge(ms, &candidate),
            read_as_applied(&in_use, &candidate),
        ] {
            let judged = judged.unwrap_or_else(|refusal| {
                panic!(
                    "{member}: {} {:?}",
                    refusal.problem().as_str(),
                    refusal.cause()
                )
            });
            assert_eq!(judged.kind, InstanceChangeKind::Change, "{member}");
            assert_eq!(
                judged.instance,
                Some((D.to_owned(), in_use.ids[1])),
                "{member}"
            );
            assert_eq!(judged.changed_members, [member], "{member}");
        }
        let quiet = [
            "recognition_package",
            "startup_package",
            "touch_backend",
            "capture_backend",
        ]
        .contains(&member);
        assert_eq!(
            handset_member_change(member) == Some(InstanceMemberChange::Quiet),
            quiet,
            "{member}"
        );
    }

    let started = with_members(&in_use, 1, &[("start_emulator", json!(true))]);
    let refusal = refused(in_use.judge(120, &started));
    assert_eq!(refusal.problem(), InstanceChangeProblem::CandidateInvalid);
    assert_eq!(
        refusal.cause().map(|behind| behind.code().as_str()),
        Some(ActingdCode::StartEmulatorRequiresDiscoveryBinding.as_str())
    );
}

// hot3_b: on the same phone, what of D's entry only a restart takes, named by path: its application,
// alone and beside a member taken in place and (since hot slice 4) a backend, which is not named; its
// `device`, spelt otherwise; its Android user, alone and beside its two backends. Goes red when a change
// of the device behind the entry, or of its application, is taken in place.
#[test]
fn hot3_b_a_handsets_application_and_device_take_the_restart() {
    let in_use = phone_in_use();
    let application = ("application_id", json!("com.example.changed"));
    let touch = ("touch_backend", json!("maatouch"));
    for (ms, members, named) in [
        (121, vec![application.clone()], vec!["application_id"]),
        (
            122,
            vec![("stuck_recovery", json!(false)), application, touch.clone()],
            vec!["application_id"],
        ),
        (
            123,
            vec![("device", json!({"kind": "handset"}))],
            vec!["device"],
        ),
        (
            124,
            vec![("android_user_id", json!(10))],
            vec!["android_user_id"],
        ),
        (
            125,
            vec![
                touch,
                ("capture_backend", json!("scrcpy")),
                ("android_user_id", json!(10)),
            ],
            vec!["android_user_id"],
        ),
    ] {
        assert_takes_the_restart(&in_use, ms, &with_members(&in_use, 1, &members), &named);
    }
}

// hot3_c: the private binding rows. A, and the Android handsets D and E each on a phone of its own, in
// use, D's `stuck_recovery` changed: its change while both rows are those of the start. D's row bound
// again, bound to another phone, or gone is `unsupported_change` naming D among the aliases whose rows
// differ, and E's row bound again so naming E, in a dry run and in an apply's read alike. A D the start
// found no row of, or a row of the other device system, takes the restart whether a row was bound since
// or not. Goes red when an entry is changed in place over another device than the Runtime holds.
#[test]
fn hot3_c_a_handsets_entry_is_changed_only_over_the_binding_rows_of_the_start() {
    let start = |rows: Vec<Value>| {
        let ids = vec![instance_id(), instance_id(), instance_id()];
        let entries = vec![entry(A, ids[0]), handset(D, ids[1]), handset(E, ids[2])];
        in_use_bound(ids, entries, Some(rows))
    };
    let changed = |in_use: &InUse| with_members(in_use, 1, &[("stuck_recovery", json!(false))]);
    let (d, e) = (row(D, BOUND_AT_UNIX_MS), row(E, BOUND_AT_UNIX_MS));

    let in_use = start(vec![d.clone(), e.clone()]);
    let candidate = changed(&in_use);
    let judged = in_use
        .judge(131, &candidate)
        .unwrap_or_else(|refusal| panic!("the rows as they were: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Change);
    for (ms, rows, named) in [
        (132, vec![row(D, BOUND_AGAIN_UNIX_MS), e.clone()], D),
        (133, vec![member_row(D), e.clone()], D),
        (134, vec![e.clone()], D),
        (135, vec![d.clone(), row(E, BOUND_AGAIN_UNIX_MS)], E),
    ] {
        bind(in_use.root.path(), rows);
        for judged in [
            in_use.judge(ms, &candidate),
            read_as_applied(&in_use, &candidate),
        ] {
            let refusal = refused(judged);
            assert_eq!(
                refusal.problem(),
                InstanceChangeProblem::UnsupportedChange,
                "{ms}"
            );
            assert_eq!(refusal.aliases(), [named.to_owned()], "{ms}");
        }
    }

    for (ms, at_start) in [
        (136, vec![e.clone()]),
        (138, vec![ios_member_row(D), e.clone()]),
    ] {
        let in_use = start(at_start);
        let candidate = changed(&in_use);
        assert_takes_the_restart(&in_use, ms, &candidate, &["stuck_recovery"]);
        bind(in_use.root.path(), vec![d.clone(), e.clone()]);
        assert_takes_the_restart(&in_use, ms + 1, &candidate, &["stuck_recovery"]);
    }
}

// hot3_d: an iOS handset, bound by its phone's key, likewise: A and D in use, D's `stuck_recovery`
// changed is D's change, its application takes the restart.
#[test]
fn hot3_d_a_bound_ios_handsets_entry_is_changed_as_an_android_ones() {
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), ios_handset(D, ids[1])];
    let in_use = in_use_bound(ids, entries, Some(vec![ios_member_row(D)]));
    let candidate = with_members(&in_use, 1, &[("stuck_recovery", json!(false))]);
    let judged = in_use
        .judge(141, &candidate)
        .unwrap_or_else(|refusal| panic!("D changed: {}", refusal.problem().as_str()));
    assert_eq!(judged.kind, InstanceChangeKind::Change);
    assert_eq!(judged.changed_members, ["stuck_recovery"]);
    let application = [("application_id", json!("com.example.changed"))];
    assert_takes_the_restart(
        &in_use,
        142,
        &with_members(&in_use, 1, &application),
        &["application_id"],
    );
}

// ---- Since 0.12.200 (Workflow #513 hot slice 6: a handset bound anew) ----

/// The apply's read of `candidate` in the place of `in_use`'s file, the private binding file holding `rows`
/// first.
fn read_over(
    in_use: &InUse,
    candidate: &Value,
    rows: Vec<Value>,
) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
    bind(in_use.root.path(), rows);
    let sha256 = write(&in_use.root.path().join(LIVE), candidate);
    in_use.reader.reassemble_configuration(&sha256, &[])
}

/// [`read_over`] of `in_use`'s own file.
fn read_bound(
    in_use: &InUse,
    rows: Vec<Value>,
) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
    read_over(in_use, &in_use.json(), rows)
}

/// `candidate` is the change of D (at 1 of `in_use`) in its binding alone.
#[track_caller]
fn assert_bound_anew(in_use: &InUse, candidate: &ReassembledCandidate, case: &str) {
    assert_eq!(candidate.kind, InstanceChangeKind::Change, "{case}");
    assert_eq!(
        candidate.instance,
        Some((D.to_owned(), in_use.ids[1])),
        "{case}"
    );
    assert_eq!(candidate.changed_members, [DEVICE_BINDING_MEMBER], "{case}");
}

// hot6_a1: A, and the Android handsets D and E each on a phone of its own, D bound at the start or not. The
// file is the one in use and D's row alone is not: bound to another phone, the same one bound again, bound
// where it was not, or no more: D's change in its binding alone, in a dry run and in an apply's read alike,
// whose registration of D is addressed as the row says. Taken in use, the row is the one the next change is
// judged against: E's entry changed is E's change, and no difference is left. Goes red when a lone row takes
// the restart, or when the apply hands over D as it was bound before.
#[test]
fn hot6_a1_a_handsets_row_alone_is_its_change_and_its_registration_follows_it() {
    use actingcommand_contract::{
        HandsetBindingExpectation, HandsetBindingFile, HandsetBindingTarget, RuntimeHandsetBinding,
        SecretField, SecretFingerprinter, handset_registry_sha256,
    };
    use actingcommand_ledger::Sha256SecretFingerprinter;
    let (d, e) = (row(D, BOUND_AT_UNIX_MS), row(E, BOUND_AT_UNIX_MS));
    let elsewhere = member_row(D);
    let serial = |row: &Value| row["serial"].as_str().expect("a serial").to_owned();
    for (ms, case, at_start, now) in [
        (151, "another phone", Some(&d), Some(&elsewhere)),
        (
            153,
            "the same phone again",
            Some(&d),
            Some(&row(D, BOUND_AGAIN_UNIX_MS)),
        ),
        (155, "a first phone", None, Some(&d)),
        (157, "no phone any more", Some(&d), None),
    ] {
        let rows = |of_d: Option<&Value>| {
            of_d.into_iter()
                .chain([&e])
                .cloned()
                .collect::<Vec<Value>>()
        };
        let ids = vec![instance_id(), instance_id(), instance_id()];
        let entries = vec![entry(A, ids[0]), handset(D, ids[1]), handset(E, ids[2])];
        let in_use = in_use_bound(ids, entries, Some(rows(at_start)));
        bind(in_use.root.path(), rows(now));
        let judged = in_use
            .judge(ms, &in_use.json())
            .unwrap_or_else(|refusal| panic!("{case}, the dry run: {refusal:?}"));
        assert_bound_anew(&in_use, &judged, case);

        let applied = read_bound(&in_use, rows(now))
            .unwrap_or_else(|refusal| panic!("{case}, the apply: {refusal:?}"));
        assert_bound_anew(&in_use, &applied.candidate, case);
        assert_eq!(applied.application_id, None, "{case}");
        let Some(AddedInstance::Registered(spec)) = applied.added else {
            panic!("{case}: D's registration is handed over");
        };
        assert_eq!(spec.alias(), D, "{case}");
        assert_eq!(spec.instance_id(), in_use.ids[1], "{case}");
        let InstanceMode::Real(registration) = spec.mode() else {
            panic!("{case}: D is a device");
        };
        let addressed = registration.input_target().adb_arg();
        match now {
            Some(now) => assert_eq!(addressed, serial(now), "{case}"),
            None => assert_ne!(addressed, serial(&d), "{case}"),
        }

        assert!(
            in_use.reader.adopt(&applied.candidate.config_sha256),
            "{case}: the files are in use"
        );
        let unchanged = in_use
            .judge(ms, &in_use.json())
            .unwrap_or_else(|refusal| panic!("{case}, once in use: {refusal:?}"));
        assert_eq!(unchanged.kind, InstanceChangeKind::Unchanged, "{case}");
        let next = in_use
            .judge(
                ms + 1,
                &with_members(&in_use, 2, &[("stuck_recovery", json!(false))]),
            )
            .unwrap_or_else(|refusal| panic!("{case}, E changed next: {refusal:?}"));
        assert_eq!(next.instance, Some((E.to_owned(), in_use.ids[2])), "{case}");
    }

    // A legacy explicit entry is not in the handset list, but can use either phone.
    // Check the same guarded request before and after the Lab's private file swap.
    let old = serial(&d);
    let new = serial(&elsewhere);
    let keys = Sha256SecretFingerprinter::new(b"0123456789abcdef").expect("the test keyer");
    let key = |serial: &str| {
        keys.fingerprint(SecretField::DeviceSerial, serial)
            .expect("the device key")
            .as_str()
            .to_owned()
    };
    let occupied = Some(InstanceChangeProblem::OtherInstancesAffected);
    for (selector, problem) in [
        (old.as_str(), occupied),
        (new.as_str(), occupied),
        ("usb:1-2", Some(InstanceChangeProblem::UnsupportedChange)),
        ("TESTSERIAL0513-elsewhere", None),
    ] {
        let ids = vec![instance_id(), instance_id()];
        let mut explicit = handset(A, ids[0]);
        explicit["device"] = Value::Null;
        explicit["serial"] = json!(selector);
        explicit["connect"] = json!(false);
        let entries = vec![explicit, handset(D, ids[1])];
        let held = in_use_bound(ids, entries, Some(vec![d.clone()]));
        let root = held.root.path();
        let live = root.join(LIVE);
        let file = config::load(&live).expect("the configuration");
        let hash = file.config_sha256().expect("its digest");
        let target = key(&new);
        let staged = devices::stage_android_binding(
            &devices::AndroidBinding {
                config: &live,
                install_root: root,
                alias: D,
                device_key: &target,
                salt: None,
                acib: &|_, _| panic!("no iOS request"),
                adb: &|_, _| {
                    AdbRun::Printed(format!("List of devices attached\n{new} device usb:1-1\n"))
                },
            },
            158,
        )
        .expect("the Lab's candidate");
        let part = file.binding_image(Some(158)).expect("the staged rows");
        let HandsetBindingFile::Present { sha256 } = &part.version else {
            panic!("a candidate is present");
        };
        let source = RuntimeHandsetBinding {
            instance_id: held.ids[1],
            instance_alias: D.to_owned(),
            system: DeviceSystem::Android,
            device_group: None,
            device_key: Some(key(&old)),
        };
        let mut expected = HandsetBindingExpectation {
            owner_epoch: *IdentifierIssuer::new()
                .expect("issuer")
                .mint_owner_epoch()
                .expect("epoch")
                .transport(),
            selection_observed_at_unix_ms: 1,
            config_version: 1,
            overrides_observed_at_unix_ms: None,
            registry_sha256: handset_registry_sha256(std::slice::from_ref(&source)),
            source,
            target: HandsetBindingTarget::Bind { device_key: target },
            previous_file: HandsetBindingFile::Present {
                sha256: staged.read_sha256.expect("the old rows"),
            },
            candidate_sha256: sha256.clone(),
            stage_ms: Some(158),
        };
        for dry in [true, false] {
            if !dry {
                fs::rename(staged.part.as_ref().expect("the part"), &staged.live)
                    .expect("the swap");
                expected.stage_ms = None;
            }
            let read = held.reader.reassemble_binding(hash, &expected, dry, &[]);
            let check = held.reader.verify_binding(hash, &expected, dry);
            for refusal in [read.err(), check.err()] {
                assert_eq!(
                    refusal.as_ref().map(InstanceChangeRefusal::problem),
                    problem
                );
                let shown = format!("{refusal:?}");
                assert!(!shown.contains(SERIAL) && !shown.contains(selector));
            }
        }
        // The ordinary reader still accepts the original form of a one-row change.
        assert!(held.reader.reassemble_configuration(hash, &[]).is_ok());
    }
}

// hot6_a2: what is no one handset's row alone, in a dry run and in an apply's read alike: the rows of D and
// E both bound again, and D's row now of the other device system, are `unsupported_change` naming whose rows
// differ, as before; one member of a phone's group bound elsewhere or to nothing is what a start refuses,
// `candidate_invalid`. Goes red when half of such a change is made.
#[test]
fn hot6_a2_two_rows_another_system_and_one_of_a_group_are_no_handsets_change() {
    let ids = vec![instance_id(), instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), handset(D, ids[1]), handset(E, ids[2])];
    let (d, e) = (row(D, BOUND_AT_UNIX_MS), row(E, BOUND_AT_UNIX_MS));
    let in_use = in_use_bound(ids, entries, Some(vec![d, e.clone()]));
    let both = vec![row(D, BOUND_AGAIN_UNIX_MS), row(E, BOUND_AGAIN_UNIX_MS)];
    for (ms, rows, named) in [
        (161, both, vec![D, E]),
        (162, vec![ios_member_row(D), e], vec![D]),
    ] {
        bind(in_use.root.path(), rows.clone());
        let dry_run = refused(in_use.judge(ms, &in_use.json()));
        let apply = refused(read_bound(&in_use, rows).map(|applied| applied.candidate));
        for refusal in [dry_run, apply] {
            assert_eq!(
                refusal.problem(),
                InstanceChangeProblem::UnsupportedChange,
                "{ms}"
            );
            assert_eq!(refusal.aliases(), named, "{ms}");
        }
    }

    let in_use = phone_in_use();
    for (ms, rows) in [
        (163, vec![row(D, BOUND_AGAIN_UNIX_MS), member_row(E)]),
        (164, vec![member_row(E)]),
    ] {
        bind(in_use.root.path(), rows.clone());
        let dry_run = refused(in_use.judge(ms, &in_use.json()));
        let apply = refused(read_bound(&in_use, rows).map(|applied| applied.candidate));
        for refusal in [dry_run, apply] {
            assert_eq!(
                refusal.problem(),
                InstanceChangeProblem::CandidateInvalid,
                "{ms}"
            );
        }
    }
}

// hot6_a3: an iOS handset, bound by its phone's key, likewise: D bound to another phone and to none.
#[test]
fn hot6_a3_an_ios_handsets_row_alone_is_its_change() {
    use actingcommand_contract::{
        DEVICE_BINDINGS_SCHEMA, DeviceBindingsFile, HandsetBindingExpectation, HandsetBindingFile,
        HandsetBindingTarget, RuntimeHandsetBinding, handset_registry_sha256,
    };
    let mut elsewhere = ios_member_row(D);
    elsewhere["device_key"] = json!(format!("sha256:{}", "c4".repeat(32)));
    for (ms, now) in [(171, vec![elsewhere]), (172, Vec::new())] {
        let ids = vec![instance_id(), instance_id()];
        let entries = vec![entry(A, ids[0]), ios_handset(D, ids[1])];
        let in_use = in_use_bound(ids, entries, Some(vec![ios_member_row(D)]));
        bind(in_use.root.path(), now.clone());
        let judged = in_use
            .judge(ms, &in_use.json())
            .unwrap_or_else(|refusal| panic!("{ms}, the dry run: {refusal:?}"));
        assert_bound_anew(&in_use, &judged, "the dry run");
        let applied = read_bound(&in_use, now)
            .unwrap_or_else(|refusal| panic!("{ms}, the apply: {refusal:?}"));
        assert_bound_anew(&in_use, &applied.candidate, "the apply");
        assert!(
            matches!(applied.added, Some(AddedInstance::Registered(spec)) if spec.alias() == D),
            "{ms}"
        );
    }

    // A first binding over a missing file, then an explicit unbind. The configuration stays
    // byte-identical throughout, so its hash alone cannot identify either pending change.
    let ids = vec![instance_id(), instance_id()];
    let entries = vec![entry(A, ids[0]), ios_handset(D, ids[1])];
    let in_use = in_use_of(ids, entries);
    let root = in_use.root.path();
    let live = root.join(LIVE);
    let file = config::load(&live).expect("the same configuration");
    let hash = file.config_sha256().expect("its digest");
    let reader = &in_use.reader;
    let source = RuntimeHandsetBinding {
        instance_id: in_use.ids[1],
        instance_alias: D.to_owned(),
        system: DeviceSystem::Ios,
        device_group: None,
        device_key: None,
    };
    let phone = ios_member_row(D);
    let key = phone["device_key"]
        .as_str()
        .expect("the phone key")
        .to_owned();
    bind(root, vec![phone]);
    let mut expected = HandsetBindingExpectation {
        owner_epoch: *IdentifierIssuer::new()
            .expect("issuer")
            .mint_owner_epoch()
            .expect("epoch")
            .transport(),
        selection_observed_at_unix_ms: 1,
        config_version: 1,
        overrides_observed_at_unix_ms: None,
        registry_sha256: handset_registry_sha256(std::slice::from_ref(&source)),
        source,
        target: HandsetBindingTarget::Bind {
            device_key: key.clone(),
        },
        previous_file: HandsetBindingFile::Absent,
        candidate_sha256: devices::live_sha256(&root.join("state"))
            .expect("live")
            .expect("a file"),
        stage_ms: None,
    };
    let first = reader
        .reassemble_binding(hash, &expected, false, &[])
        .expect("a first phone");
    assert_bound_anew(&in_use, &first.candidate, "first binding");
    assert!(!reader.adopt(hash));
    let mut other = expected.clone();
    other.config_version += 1;
    assert!(!reader.adopt_binding(hash, &other));
    assert!(reader.adopt_binding(hash, &expected));
    assert!(
        reader
            .reassemble_binding(hash, &expected, false, &[])
            .is_err()
    );

    let staged = devices::stage_unbinding(&live, D, 173).expect("the Lab stages the unbind");
    assert_eq!(
        staged.read_sha256.as_ref(),
        Some(&expected.candidate_sha256)
    );
    let empty = serde_json::to_vec_pretty(&DeviceBindingsFile {
        schema: DEVICE_BINDINGS_SCHEMA.to_owned(),
        bindings: Vec::new(),
    })
    .expect("the unbound document");
    expected.source.device_key = Some(key);
    expected.registry_sha256 = handset_registry_sha256(std::slice::from_ref(&expected.source));
    expected.previous_file = HandsetBindingFile::Present {
        sha256: expected.candidate_sha256,
    };
    expected.candidate_sha256 =
        actingcommand_runtime_config::sha256_text(&empty)["sha256:".len()..].to_owned();
    expected.target = HandsetBindingTarget::Unbind;
    expected.stage_ms = Some(173);
    let before = listing(root);
    let dry = reader
        .reassemble_binding(hash, &expected, true, &[])
        .expect("exact part");
    assert_bound_anew(&in_use, &dry.candidate, "staged unbind");
    assert!(reader.verify_binding(hash, &expected, true).is_ok());
    assert_eq!(listing(root), before);
    let mut apply = expected.clone();
    apply.stage_ms = None;
    assert!(!reader.adopt_binding(hash, &apply));
    assert!(reader.reassemble_binding(hash, &apply, false, &[]).is_err());
    config::write_private_file_for_test(&root.join("state"), &empty);
    assert!(reader.verify_binding(hash, &expected, true).is_err());
    let done = reader
        .reassemble_binding(hash, &apply, false, &[])
        .expect("live unbind");
    assert_eq!(done.candidate, dry.candidate);
    bind(root, Vec::new());
    assert!(
        reader.verify_binding(hash, &apply, false).is_err(),
        "same rows, other bytes"
    );
    config::write_private_file_for_test(&root.join("state"), &empty);
    assert!(reader.verify_binding(hash, &apply, false).is_ok());
    assert!(reader.adopt_binding(hash, &apply));
    assert!(!reader.adopt_binding(hash, &apply));
}

// hot6_a4: D and E, the applications of one phone, in use. The Lab's own `devices bind` of D to another
// phone, on a scripted listing, writes both rows: the running Runtime's reader takes the file for no one
// handset's change (`unsupported_change` naming both, not `candidate_invalid`), and a start assembles it, the
// two bound to that phone. Goes red when the Lab moves D alone.
#[test]
fn hot6_a4_the_lab_binds_a_phones_group_whole_and_a_start_takes_it() {
    use actingcommand_contract::{
        DEVICE_BINDINGS_SCHEMA, DEVICE_BINDINGS_SCHEMA_V2, HandsetBindingFile,
        HandsetBindingTarget, HandsetGroupBindingExpectation, HandsetGroupSource,
        RuntimeHandsetBinding, SecretField, SecretFingerprinter, handset_registry_sha256,
    };
    use actingcommand_ledger::Sha256SecretFingerprinter;
    use sha2::{Digest, Sha256};
    let in_use = phone_in_use();
    let root = in_use.root.path();
    let live = root.join(LIVE);
    let mut argv = ["devices", "bind", D, "usb:7", "--config"]
        .map(OsString::from)
        .to_vec();
    argv.extend([
        live.clone().into_os_string(),
        "--root".into(),
        root.as_os_str().to_owned(),
    ]);
    let listing = |_: &Path, _: u16| {
        AdbRun::Printed(format!(
            "List of devices attached\n{SERIAL}-hot6 device usb:1-1 transport_id:7\n"
        ))
    };
    let exit = devices::dispatch_with(&argv, &listing).expect("devices answers");
    assert_eq!(exit.code, 0, "{exit:?}");
    let line = exit.line.expect("the line encodes");
    assert_eq!(line["changed_aliases"], json!([D, E]));

    let sha256 = write(&live, &in_use.json());
    let applied = in_use.reader.reassemble_configuration(&sha256, &[]);
    let refusal = refused(applied.map(|applied| applied.candidate));
    assert_eq!(refusal.problem(), InstanceChangeProblem::UnsupportedChange);
    assert_eq!(refusal.aliases(), [D, E]);

    let read = config::load(&live).expect("it reads");
    let assembly = crate::assemble_configuration(read)
        .unwrap_or_else(|error| panic!("a start takes it: {}", error.outcome()));
    assert!(assembly.unbound_handsets.is_empty());
    let image = assembly.device_bindings.expect("the rows it bound by");
    let elsewhere = format!("{SERIAL}-hot6");
    for alias in [D, E] {
        let bound_to = image.rows.get(alias).and_then(|row| row.serial());
        assert_eq!(bound_to, Some(elsewhere.as_str()), "{alias}");
    }

    // The guarded group operation, unlike the single change above, must prove the whole
    // declaration. Confirmation uses alias order, not file order or the smallest id first.
    let keys = Sha256SecretFingerprinter::new(b"0123456789abcdef").expect("the test keyer");
    let key = |serial: &str| {
        keys.fingerprint(SecretField::DeviceSerial, serial)
            .expect("a device key")
            .as_str()
            .to_owned()
    };
    let old = format!("{SERIAL}-ag1");
    let new = format!("{SERIAL}-other");
    for (system, single, occupied) in [
        (DeviceSystem::Android, false, None),
        (DeviceSystem::Ios, false, None),
        (DeviceSystem::Android, true, None),
        (DeviceSystem::Ios, true, None),
        (DeviceSystem::Android, false, Some(&old)),
        (DeviceSystem::Android, false, Some(&new)),
    ] {
        let mut pair = [instance_id(), instance_id()];
        pair.sort();
        let [small, large] = pair;
        let mut selected = vec![(D, large)];
        if !single {
            selected.push((E, small));
        }
        let mut entries = selected
            .iter()
            .rev()
            .map(|&(alias, id)| phone_of(system, alias, id))
            .collect::<Vec<_>>();
        let other = instance_id();
        entries.push(handset(C, other));
        if let Some(serial) = occupied {
            let mut legacy = addressed(A, instance_id());
            legacy["serial"] = json!(serial);
            entries.push(legacy);
        }
        let mut original = vec![row(C, BOUND_AT_UNIX_MS)];
        for &(alias, _) in selected.iter().rev() {
            original.push(phone_row(system, alias));
        }
        let held = in_use_bound(pair.to_vec(), entries, Some(original.clone()));
        let root = held.root.path();
        let state = root.join("state");
        let file = config::load(&root.join(LIVE)).expect("the same configuration");
        let hash = file.config_sha256().expect("its digest");
        let reader = &held.reader;
        let (schema, previous, target) = match system {
            DeviceSystem::Android => (DEVICE_BINDINGS_SCHEMA, key(&old), key(&new)),
            DeviceSystem::Ios => (
                DEVICE_BINDINGS_SCHEMA_V2,
                format!("sha256:{}", "c3".repeat(32)),
                format!("sha256:{}", "c4".repeat(32)),
            ),
        };
        let members = selected
            .iter()
            .map(|&(alias, id)| RuntimeHandsetBinding {
                instance_id: id,
                instance_alias: alias.to_owned(),
                system,
                device_group: Some(GROUP.to_owned()),
                device_key: Some(previous.clone()),
            })
            .collect::<Vec<_>>();
        let mut registry = members.clone();
        registry.push(RuntimeHandsetBinding {
            instance_id: other,
            instance_alias: C.to_owned(),
            system: DeviceSystem::Android,
            device_group: None,
            device_key: Some(key(&format!("{SERIAL}-{C}"))),
        });
        let mut next = original.clone();
        for row in &mut next[1..] {
            match system {
                DeviceSystem::Android => row["serial"] = json!(new),
                DeviceSystem::Ios => row["device_key"] = json!(target),
            }
            row["bound_at_unix_ms"] = json!(BOUND_AGAIN_UNIX_MS);
        }
        let place = |rows: &[Value], stage| {
            let bytes =
                serde_json::to_vec(&json!({"schema": schema, "bindings": rows})).expect("rows");
            config::write_private_image_for_test(&state, stage, &bytes);
            format!("{:x}", Sha256::digest(&bytes))
        };
        let stage = Some(181);
        let expected = HandsetGroupBindingExpectation {
            owner_epoch: *IdentifierIssuer::new()
                .expect("issuer")
                .mint_owner_epoch()
                .expect("epoch")
                .transport(),
            selection_observed_at_unix_ms: 1,
            config_version: 1,
            overrides_observed_at_unix_ms: None,
            registry_sha256: handset_registry_sha256(&registry),
            source: HandsetGroupSource {
                device_group: GROUP.to_owned(),
                members,
            },
            target: HandsetBindingTarget::Bind { device_key: target },
            previous_file: HandsetBindingFile::Present {
                sha256: devices::live_sha256(&state)
                    .expect("read")
                    .expect("the file"),
            },
            candidate_sha256: place(&next, stage),
            stage_ms: stage,
        };
        let mut apply = expected.clone();
        apply.stage_ms = None;
        if occupied.is_some() {
            for (dry, request) in [(true, &expected), (false, &apply)] {
                if !dry {
                    place(&next, None);
                }
                let Err(refusal) = reader.reassemble_group_binding(hash, request, dry, &[]) else {
                    panic!("the explicit entry holds one of the phones");
                };
                assert_eq!(
                    refusal.problem(),
                    InstanceChangeProblem::OtherInstancesAffected
                );
                assert!(!format!("{refusal:?}").contains(SERIAL));
            }
            continue;
        }
        let reject = |request: &HandsetGroupBindingExpectation| {
            assert!(
                reader
                    .reassemble_group_binding(hash, request, true, &[])
                    .is_err()
            );
            assert!(reader.verify_group_binding(hash, request, true).is_err());
        };
        let mut wrong = expected.clone();
        wrong.source.members.pop();
        reject(&wrong);
        let mut reordered = next.clone();
        reordered.swap(0, 1);
        let mut unrelated = next.clone();
        unrelated[0]["bound_at_unix_ms"] = json!(BOUND_AGAIN_UNIX_MS);
        let mut partial = next.clone();
        partial[1] = original[1].clone();
        let mut changed_via = next.clone();
        changed_via[1]["bound_via"] = json!("manual");
        let mut invalid = vec![reordered, unrelated, partial, changed_via];
        if !single {
            let mut moved = next.clone();
            moved.swap(1, 2);
            let mut split = next.clone();
            split[2]["bound_at_unix_ms"] = json!(BOUND_AT_UNIX_MS);
            invalid.extend([moved, split]);
        }
        for rows in invalid {
            let mut bad = expected.clone();
            bad.candidate_sha256 = place(&rows, stage);
            reject(&bad);
        }
        place(&next, stage);
        let before = self::listing(root);
        let dry = reader
            .reassemble_group_binding(hash, &expected, true, &[])
            .expect("the full group");
        assert!(reader.verify_group_binding(hash, &expected, true).is_ok());
        assert_eq!(self::listing(root), before);
        assert!(!reader.adopt_group_binding(hash, &apply));
        assert!(
            reader
                .reassemble_group_binding(hash, &apply, false, &[])
                .is_err()
        );
        place(&next, None);
        assert!(reader.verify_group_binding(hash, &expected, true).is_err());
        let done = reader
            .reassemble_group_binding(hash, &apply, false, &[])
            .expect("the exact live group");
        assert!(reader.verify_group_binding(hash, &apply, false).is_ok());
        assert_eq!(done.candidate, dry.candidate);
        assert_eq!(
            done.candidate.instance,
            Some(if single {
                (D.to_owned(), large)
            } else {
                (E.to_owned(), small)
            })
        );
        for assembled in [dry, done] {
            let got = assembled
                .members
                .iter()
                .map(|spec| (spec.alias(), spec.instance_id()))
                .collect::<Vec<_>>();
            assert_eq!(got, selected);
            if system == DeviceSystem::Android {
                for spec in assembled.members {
                    let InstanceMode::Real(registration) = spec.mode() else {
                        panic!("the group consists of handsets");
                    };
                    assert!(registration.input_target().adb_arg() == new);
                }
            }
        }
        assert!(!reader.adopt(hash));
        let mut stale = apply.clone();
        stale.config_version += 1;
        assert!(!reader.adopt_group_binding(hash, &stale));
        assert!(reader.adopt_group_binding(hash, &apply));
        assert!(!reader.adopt_group_binding(hash, &apply));
        assert_eq!(
            held.judge(182, &held.json()).expect("in use").kind,
            InstanceChangeKind::Unchanged
        );
    }
}

// ---- Since 0.12.201 (Workflow #513: an application between an emulator and a phone) ----

/// `in_use`'s file with `entry` in the place of its entry at 1, D's.
fn with_d(in_use: &InUse, entry: Value) -> Value {
    let mut candidate = in_use.json();
    candidate["instances"][1] = entry;
    candidate
}

/// An emulator entry of `alias` and `id` that gives its address, which no discovery finds.
fn addressed(alias: &str, id: InstanceId) -> Value {
    let mut entry = handset(alias, id);
    let members = entry.as_object_mut().expect("the entry");
    members.remove("device");
    members.insert("port".to_owned(), json!(16_384));
    entry
}

/// The fixture A, `d` as D's entry at 1 and the handset E on a phone of its own in use, the private binding
/// file holding E's row and `rows`.
fn beside_a_phone(ids: &[InstanceId; 3], d: Value, rows: &[Value]) -> InUse {
    let entries = vec![entry(A, ids[0]), d, handset(E, ids[2])];
    let rows = [row(E, BOUND_AT_UNIX_MS)]
        .iter()
        .chain(rows)
        .cloned()
        .collect();
    in_use_bound(ids.to_vec(), entries, Some(rows))
}

// swap_a1: of A, the emulator D bound by its number and the handset E, D's entry become a phone's, an Android
// one and an iOS one, its application changed with it, and that phone given up for an emulator again, is D's
// change in every member that differs, with D's private row there or not: in a dry run, whose private file
// need not say yet what the apply's will, and in an apply's read, which hands the host the registration of the
// device D goes to (a phone's addressed by its row, an emulator's to be completed from a discovery) and its
// application. Taken in use each way, the file is no change any more and E's entry changed is E's. Goes red
// when either way takes the restart, when a row that comes or goes with D refuses it, and when the host is
// handed no registration.
#[test]
fn swap_a1_an_emulator_given_up_for_a_phone_and_back_is_the_instances_change() {
    let of_android = ["adb_path", "application_id", "device", "instance_index"];
    let of_ios = [
        "application_id",
        "capture_backend",
        "device",
        "instance_index",
        "touch_backend",
    ];
    for (system, members) in [
        (DeviceSystem::Android, &of_android[..]),
        (DeviceSystem::Ios, &of_ios[..]),
    ] {
        let ids = [instance_id(), instance_id(), instance_id()];
        let in_use = beside_a_phone(&ids, discovered(D, ids[1], 2), &[]);
        let android = system == DeviceSystem::Android;
        let (mut phone, d) = if android {
            (handset(D, ids[1]), row(D, BOUND_AT_UNIX_MS))
        } else {
            (ios_handset(D, ids[1]), ios_member_row(D))
        };
        phone["application_id"] = json!("com.example.changed");
        let (on_phone, on_emulator) = (with_d(&in_use, phone), in_use.json());
        let unbound = vec![row(E, BOUND_AT_UNIX_MS)];
        let bound = vec![row(E, BOUND_AT_UNIX_MS), d.clone()];
        for (ms, candidate, [before, after], application) in [
            (181, &on_phone, [&unbound, &bound], "com.example.changed"),
            (184, &on_emulator, [&bound, &unbound], "com.example.fixture"),
        ] {
            let case = format!("{}, {ms}", system.as_str());
            let assert_swap = |judged: &ReassembledCandidate, how: &str| {
                assert_eq!(judged.kind, InstanceChangeKind::Change, "{case}, {how}");
                assert_eq!(
                    judged.instance,
                    Some((D.to_owned(), ids[1])),
                    "{case}, {how}"
                );
                assert_eq!(judged.changed_members, members, "{case}, {how}");
            };
            for (ms, rows) in [(ms, before), (ms + 1, after)] {
                bind(in_use.root.path(), rows.clone());
                let judged = in_use
                    .judge(ms, candidate)
                    .unwrap_or_else(|refusal| panic!("{case}, the dry run: {refusal:?}"));
                assert_swap(&judged, "the dry run");
            }

            let applied = read_over(&in_use, candidate, after.clone())
                .unwrap_or_else(|refusal| panic!("{case}, the apply: {refusal:?}"));
            assert_swap(&applied.candidate, "the apply");
            assert_eq!(
                applied.application_id.as_deref(),
                Some(application),
                "{case}"
            );
            let to_phone = *after == bound;
            assert_eq!(
                applied.candidate.discovery_bound.contains(&ids[1]),
                !to_phone,
                "{case}"
            );
            match applied.added {
                Some(AddedInstance::Registered(spec)) => {
                    assert!(to_phone, "{case}");
                    assert_eq!(spec.alias(), D, "{case}");
                    assert_eq!(spec.instance_id(), ids[1], "{case}");
                    let InstanceMode::Real(registration) = spec.mode() else {
                        panic!("{case}: D is a device");
                    };
                    if android {
                        let serial = d["serial"].as_str().expect("a serial");
                        assert_eq!(registration.input_target().adb_arg(), serial, "{case}");
                    }
                }
                Some(AddedInstance::Deferred(_)) => assert!(!to_phone, "{case}"),
                None => panic!("{case}: D's registration is handed over"),
            }

            assert!(
                in_use.reader.adopt(&applied.candidate.config_sha256),
                "{case}: the files are in use"
            );
            let unchanged = in_use
                .judge(ms + 2, candidate)
                .unwrap_or_else(|refusal| panic!("{case}, once in use: {refusal:?}"));
            assert_eq!(unchanged.kind, InstanceChangeKind::Unchanged, "{case}");
            let mut next = candidate.clone();
            next["instances"][2]["stuck_recovery"] = json!(false);
            let next = in_use
                .judge(ms + 2, &next)
                .unwrap_or_else(|refusal| panic!("{case}, E changed next: {refusal:?}"));
            assert_eq!(next.instance, Some((E.to_owned(), ids[2])), "{case}");
        }
    }
}

// swap_a2: what stays a restart's, in a dry run and in an apply's read alike: an emulator whose entry gives
// its address, and a fixture, for a phone or a phone for such an emulator; a phone the start bound no device
// to for an emulator; one phone for one of the other device system; and an id changed beside, each naming D and
// the members of its entry. An entry in a device group in either file, with another member or alone in it, is
// refused by its declarations, before the assembly could call the file one no start takes. Goes red when such
// a file is made in place, and when a group's is said to be a wrong file.
#[test]
fn swap_a2_an_address_an_unbound_phone_another_phone_and_a_group_take_the_restart() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let id = ids[1];
    let (d, e) = (row(D, BOUND_AT_UNIX_MS), row(E, BOUND_AT_UNIX_MS));
    let both = vec![e.clone(), d.clone()];
    for (ms, was, at_start, is, now, members) in [
        (
            191,
            addressed(D, id),
            vec![],
            handset(D, id),
            both.clone(),
            vec!["device", "port"],
        ),
        (
            192,
            entry(D, id),
            vec![],
            handset(D, id),
            both.clone(),
            vec![
                "adb_path",
                "application_id",
                "capture_backend",
                "device",
                "fixture_backend",
                "touch_backend",
            ],
        ),
        (
            193,
            handset(D, id),
            vec![d.clone()],
            addressed(D, id),
            vec![e.clone()],
            vec!["device", "port"],
        ),
        (
            194,
            handset(D, id),
            vec![],
            discovered(D, id, 3),
            vec![e.clone()],
            vec!["adb_path", "device", "instance_index"],
        ),
        (
            195,
            handset(D, id),
            vec![d.clone()],
            ios_handset(D, id),
            vec![e.clone(), ios_member_row(D)],
            vec!["adb_path", "capture_backend", "device", "touch_backend"],
        ),
        (
            196,
            discovered(D, id, 2),
            vec![],
            handset(D, instance_id()),
            both,
            vec!["instance_id"],
        ),
    ] {
        let in_use = beside_a_phone(&ids, was, &at_start);
        bind(in_use.root.path(), now);
        assert_takes_the_restart(&in_use, ms, &with_d(&in_use, is), &members);
    }

    let joins = in_use_bound(
        ids.to_vec(),
        vec![
            entry(A, ids[0]),
            discovered(D, id, 2),
            phone_member(E, ids[2]),
        ],
        Some(vec![member_row(E)]),
    );
    let alone = in_use_bound(
        ids.to_vec(),
        vec![entry(A, ids[0]), phone_member(D, id)],
        Some(vec![member_row(D)]),
    );
    let leaves = phone_in_use();
    let of_leaves = leaves.ids[1];
    for (ms, case, in_use, is, now, others) in [
        (
            197,
            "a phone others are on",
            &joins,
            phone_member(D, id),
            vec![member_row(D), member_row(E)],
            &[E][..],
        ),
        (
            198,
            "a phone others stay on",
            &leaves,
            discovered(D, of_leaves, 3),
            vec![member_row(E)],
            &[E][..],
        ),
        (
            199,
            "a group of one",
            &alone,
            discovered(D, id, 3),
            vec![],
            &[][..],
        ),
    ] {
        let candidate = with_d(in_use, is);
        let dry_run = refused(in_use.judge(ms, &candidate));
        assert_group_restarts(&dry_run, D, others, case);
        let apply = refused_apply(in_use, &candidate, now);
        assert_group_restarts(&apply, D, others, case);
    }
}

// swap_a3: the rest of the private binding file is judged as for any change: with D's row there and E's bound
// again D's phone is `unsupported_change` naming E, whose binding a start alone reads anew, and D bound to
// E's own phone, no group named, is what a start refuses, `candidate_invalid`; in a dry run and in an apply's
// read alike. Goes red when a phone is taken over another handset's changed row, or from under another
// application.
#[test]
fn swap_a3_the_other_phones_rows_stay_and_their_phones_are_theirs() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let in_use = beside_a_phone(&ids, discovered(D, ids[1], 2), &[]);
    let candidate = with_d(&in_use, handset(D, ids[1]));
    let (d, e) = (row(D, BOUND_AT_UNIX_MS), row(E, BOUND_AT_UNIX_MS));
    let mut on_the_same = d.clone();
    on_the_same["serial"] = e["serial"].clone();

    let bound_again = vec![row(E, BOUND_AGAIN_UNIX_MS), d];
    bind(in_use.root.path(), bound_again.clone());
    let dry_run = refused(in_use.judge(201, &candidate));
    let apply = refused_apply(&in_use, &candidate, bound_again);
    for refusal in [dry_run, apply] {
        assert_eq!(refusal.problem(), InstanceChangeProblem::UnsupportedChange);
        assert_eq!(refusal.aliases(), [E.to_owned()]);
    }

    let shared = vec![e, on_the_same];
    bind(in_use.root.path(), shared.clone());
    let dry_run = refused(in_use.judge(202, &candidate));
    let apply = refused_apply(&in_use, &candidate, shared);
    for refusal in [dry_run, apply] {
        assert_eq!(refusal.problem(), InstanceChangeProblem::CandidateInvalid);
        assert_eq!(
            refusal.cause().map(|cause| cause.code().as_str()),
            Some(ActingdCode::DeviceGroupConfigInvalid.as_str())
        );
    }
}
