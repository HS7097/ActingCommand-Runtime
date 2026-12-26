// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-4 (`contracts/runtime-interface.md`, "A change of an entry"): a file that changes
// one instance's entry, judged and applied through the daemon's own reader, assembly and backend
// table, on real files, on the hosts and the client of `gate_513_b1_1b`. The instances are fixtures;
// the ids, names and values are made up; no device is touched. The members taken only while the
// instance is quiet, and those a fixture's entry cannot name, are the host's gate
// (`gate_513_b1_1b::edit` of the runtime host); the members only a restart takes are
// `gate_513_b1_1a`'s.

use crate::gate_513_b1_1b::{
    LIVE, entry, file, file_state, instance_id, problem, start_from_file, write,
};
use actingcommand_contract::{InstanceChange, InstanceChangeKind};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use serde_json::{Value, json};
use tempfile::TempDir;

const A: &str = "b1_4.a";
const B: &str = "b1_4.b";

/// `value` written as the candidate `<file>.new-<ms>.part` under `root` and asked as a dry run.
fn dry_run(
    root: &TempDir,
    client: &RuntimeClient,
    ms: usize,
    value: &Value,
) -> Result<InstanceChange, String> {
    let part = format!("{LIVE}.new-{ms}.part");
    let sha256 = write(&root.path().join(&part), value);
    client
        .apply_instance_change(&sha256, Some(part.as_str()), true)
        .map_err(|error| problem(&error))
}

/// `value` written as the configuration file under `root` and applied.
fn apply(root: &TempDir, client: &RuntimeClient, value: &Value) -> Result<InstanceChange, String> {
    let sha256 = write(&root.path().join(LIVE), value);
    client
        .apply_instance_change(&sha256, None, false)
        .map_err(|error| problem(&error))
}

/// The members of an entry a running Runtime takes in place that a fixture's entry can name, each
/// with a value other than the one in use.
fn in_place() -> Vec<(&'static str, Value)> {
    vec![
        ("start_paused", json!(false)),
        ("stuck_recovery", json!(false)),
        ("stuck_recovery_cooldown_secs", json!(300)),
        ("recovery_ladder_profile", json!("without_emulator_restart")),
        ("start_emulator", json!(false)),
        ("idle", json!({"action": "none", "min_gap_ms": 3_600_000})),
        ("scheduling", json!({"no_progress": {"enabled": false}})),
        ("execution", json!({"template_allowance_milli": 10})),
        ("display_safe_area", json!({"model": "neutral.model"})),
        (
            "display_layout",
            json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"}),
        ),
    ]
}

// (1) From a file of A and B: each member of A's entry a running Runtime takes in place, added to the
// file one after the other. Of each, the dry run of the candidate answers A's change in that member
// alone, needing no quiet, and leaves the Runtime's configuration facts as they were; the apply of
// the file answers the same change, not a dry run, and records the file's rows. The host closed and
// started from the file on disk, as the daemon starts it, holds the same configuration facts, the same
// pauses (none) and the same first-start pauses applied (none); the next member is changed on that
// host. Goes red when a member is not taken, or when a start of the file records other rows of A
// than the apply did.
#[test]
fn b1_4_actingd_each_member_taken_in_place_leaves_what_a_restart_of_the_file_holds() {
    let root = TempDir::new().expect("tempdir");
    let mut value = file(
        root.path(),
        vec![entry(A, instance_id()), entry(B, instance_id())],
    );
    write(&root.path().join(LIVE), &value);
    let (mut host, mut client) = start_from_file(&root);
    for (ms, (member, changed)) in in_place().into_iter().enumerate() {
        value["instances"][0][member] = changed;
        let before = file_state(&host);
        let judged = dry_run(&root, &client, ms, &value)
            .unwrap_or_else(|refused| panic!("{member}: the dry run: {refused}"));
        assert!(judged.dry_run, "{member}");
        assert_eq!(judged.kind, InstanceChangeKind::Change, "{member}");
        assert_eq!(judged.instance_alias.as_deref(), Some(A), "{member}");
        assert_eq!(judged.changed_members, [member], "{member}");
        assert!(!judged.needs_quiet(), "{member}");
        assert_eq!(file_state(&host), before, "{member}: nothing recorded");

        let applied = apply(&root, &client, &value)
            .unwrap_or_else(|refused| panic!("{member}: the apply: {refused}"));
        assert!(!applied.dry_run, "{member}");
        assert_eq!(applied.changed_members, [member], "{member}");
        let after = file_state(&host);
        assert_ne!(after, before, "{member}: the file's rows are recorded");

        drop(client);
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{member}"
        );
        host.close().expect("close the host");
        (host, client) = start_from_file(&root);
        assert_eq!(
            file_state(&host),
            after,
            "{member}: a restart holds the same"
        );
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (2) What is no such change, each refused with its problem in a dry run and an apply alike, the
// configuration facts as they were: A's and B's entries changed at once and A's beside a top-level
// key (`not_single_instance`), and `start_paused` named `true` on a running instance, which a start of
// the file would pause (`unsupported_change`).
#[test]
fn b1_4_actingd_a_change_beside_another_and_a_first_start_pause_are_refused() {
    let root = TempDir::new().expect("tempdir");
    let value = file(
        root.path(),
        vec![entry(A, instance_id()), entry(B, instance_id())],
    );
    write(&root.path().join(LIVE), &value);
    let (host, client) = start_from_file(&root);
    let before = file_state(&host);
    let mut both = value.clone();
    both["instances"][0]["stuck_recovery"] = json!(false);
    both["instances"][1]["stuck_recovery"] = json!(false);
    let mut beside = value.clone();
    beside["instances"][0]["stuck_recovery"] = json!(false);
    beside["frame_retention_dedup_lab"] = json!(true);
    let mut held = value;
    held["instances"][0]["start_paused"] = json!(true);
    for (ms, changed, expected) in [
        (1, both, InstanceChangeProblem::NotSingleInstance),
        (2, beside, InstanceChangeProblem::NotSingleInstance),
        (3, held, InstanceChangeProblem::UnsupportedChange),
    ] {
        assert_eq!(
            dry_run(&root, &client, ms, &changed).expect_err("the dry run is refused"),
            expected.as_str(),
            "{ms}"
        );
        assert_eq!(
            apply(&root, &client, &changed).expect_err("the apply is refused"),
            expected.as_str(),
            "{ms}"
        );
        assert_eq!(file_state(&host), before, "{ms}: nothing changes");
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
