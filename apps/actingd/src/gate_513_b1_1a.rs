// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-1a (the coordinator's shape for changing instances while the Runtime runs): the
// daemon's reader of its own configuration file (`instance_change.rs`), on real files. A
// configuration of two fixture entries, A and B (B naming `start_paused` `false`), is read and
// assembled as a start reads and assembles it; candidates are written beside it as
// `actingd.config.json.new-<ms>.part` and judged against it: an instance added, removed or changed;
// two instances changed; a top-level key changed, alone and beside one instance's change; the
// entries' order; a changed `instance_id`; a hash that is not the file's; a name that is no
// candidate's; a missing candidate; a candidate a start refuses; and the file itself. The ids,
// names and paths are made up; no Runtime runs and no device is touched.

use crate::config;
use crate::instance_change::{ConfigReassembler, ReadConfig};
use actingcommand_contract::{
    IdentifierIssuer, InstallConfigPurpose, InstanceChangeKind, InstanceId,
};
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use actingcommand_runtime_host::{
    InstanceChangeRefusal, InstanceReassembler, ReassembledCandidate,
};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const A: &str = "b1_1a.a";
const B: &str = "b1_1a.b";
const C: &str = "b1_1a.c";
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

/// The configuration file's JSON around `entries`.
fn file(root: &TempDir, entries: Vec<Value>) -> Value {
    json!({
        "schema_version": "actingcommand.actingd.config.v1",
        "state_root": root.path().join("state"),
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

/// The configuration in use, A and B, as a start reads and assembles it, and its reader.
struct InUse {
    root: TempDir,
    ids: [InstanceId; 2],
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

fn in_use() -> InUse {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let in_use_json = file(&root, entries(ids));
    let live = root.path().join(LIVE);
    write(&live, &in_use_json);
    let read_file =
        config::load_for(&live, InstallConfigPurpose::CandidateCheck).expect("the file reads");
    let read = ReadConfig::of(&read_file);
    let assembly = crate::assemble_configuration(read_file)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let reader = read
        .reassembler(assembly.device_bindings, &assembly.device_groups)
        .expect("a file the start's reader read has a canonical form");
    InUse { root, ids, reader }
}

/// A's and B's entries, B naming `start_paused` `false`.
fn entries(ids: [InstanceId; 2]) -> Vec<Value> {
    let mut b = entry(B, ids[1]);
    b["start_paused"] = json!(false);
    vec![entry(A, ids[0]), b]
}

impl InUse {
    /// The configuration in use's JSON.
    fn json(&self) -> Value {
        file(&self.root, entries(self.ids))
    }

    /// `value` written as the candidate `actingd.config.json.new-<ms>.part`, judged with its own
    /// hash.
    fn judge(&self, ms: u64, value: &Value) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        let part = format!("{LIVE}.new-{ms}.part");
        let sha256 = write(&self.root.path().join(&part), value);
        self.reader.reassemble_candidate(&part, &sha256)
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
        let refusal = refused(in_use.reader.reassemble_candidate(&part, &sha256));
        assert_eq!(
            refusal.problem(),
            InstanceChangeProblem::CandidateNameInvalid,
            "{part}"
        );
    }

    let refusal = refused(
        in_use
            .reader
            .reassemble_candidate(&format!("{LIVE}.new-10.part"), &sha256),
    );
    assert_eq!(
        refusal.problem(),
        InstanceChangeProblem::CandidateUnreadable
    );

    let part = format!("{LIVE}.new-11.part");
    let written = write(&in_use.root.path().join(&part), &value);
    let mut other = written.clone();
    let last = if written.ends_with('0') { "1" } else { "0" };
    other.replace_range(other.len() - 1.., last);
    let refusal = refused(in_use.reader.reassemble_candidate(&part, &other));
    assert_eq!(refusal.problem(), InstanceChangeProblem::ConfigChanged);

    let mut not_loopback = in_use.json();
    not_loopback["bind_host"] = json!("192.0.2.1");
    let refusal = refused(in_use.judge(12, &not_loopback));
    assert_eq!(refusal.problem(), InstanceChangeProblem::CandidateInvalid);
}
