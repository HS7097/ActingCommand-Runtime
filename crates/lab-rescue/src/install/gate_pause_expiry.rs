// SPDX-License-Identifier: AGPL-3.0-only

// PAUSE-EXPIRY fix round 1 (`contracts/scheduling-pause.md`, "Persistence and expiry"; the
// coordinator's ruling: no tool borrows a pause that ends by itself, which would end in the middle
// of its work): the rescue module's holds borrow another party's pause of an instance they take
// only when that pause has no deadline, and pause nothing when one has. On the fake host of
// `fixture.rs` and its fake Runtime, whose status shows a pause with a deadline as a Runtime of
// `runtime-client` 28 shows it on the module's connection:
// - the pause step (`hold::run_pause`, the step of a deploy, a rollback, a `down` and a
//   placement): an instance of the intent another party paused with a deadline since S0 ends the
//   step `runtime_stop_failed` for it, caused by `scheduling_pause_held_until_deadline` (that
//   pause's reason and deadline), before any pause is sent; nothing drained;
// - the hold of `down` (`deploy::hold_start`): an instance another party holds with a deadline is
//   not borrowed: refused the same way before anything is paused or closed, that pause untouched;
// - the pause of an added instance (`pause_added`): one the Runtime started with another party's
//   pause with a deadline is not taken as paused: the command ends `post_check_failed` caused by
//   that code, nothing paused, and a pause by hand is named.
// No device, no emulator, no sleep.

use super::fixture::FakeHost;
use super::gate_421_inst5::{ADDED, add, calls, running, top_code, top_value};
use super::hold::{self, PauseIntent};
use crate::agent_channel::Answer as Answered;
use crate::codes::InstallLocation;
use crate::rescue::{self, Context};
use actingcommand_contract::SchedulingPauseReason;
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use tempfile::TempDir;

/// Another party's hold that ends by itself, and its deadline.
const HOLD: &str = "agent.hold";
const DEADLINE: u64 = 1_700_000_060_000;
/// The code the hold ends with.
const HELD_UNTIL: &str = "scheduling_pause_held_until_deadline";

/// The rescue row `name` with `params` on `root`, as a Lab process the UI started; its one line and
/// exit code (as `gate_421_inst5`'s).
fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
    let context = Context {
        host,
        location: &location,
        initiator: Initiator::LabRescue,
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

/// `outcome` names `scheduling_pause_held_until_deadline` with [`HOLD`] and [`DEADLINE`] among its
/// causes.
#[track_caller]
fn assert_held_until_cause(outcome: &Value) {
    let text = outcome.to_string();
    assert!(
        text.contains(&format!("\"{HELD_UNTIL}\"")),
        "the cause: {outcome}"
    );
    assert!(
        text.contains(&format!("\"pause_reason\":\"{HOLD}\""))
            && text.contains("\"due_at_unix_ms\"")
            && text.contains(&DEADLINE.to_string()),
        "the cause's values: {outcome}"
    );
}

/// The calls of the fake Runtime that pause an instance.
fn pauses(host: &FakeHost) -> Vec<String> {
    calls(host)
        .into_iter()
        .filter(|call| call.starts_with("pause "))
        .collect()
}

#[test]
fn pause_expiry_the_pause_step_pauses_nothing_when_an_instance_is_held_with_a_deadline() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    host.runtime.boot(&["neutral.a", "neutral.b"]);
    host.runtime.pause_until("neutral.b", HOLD, DEADLINE);
    let reason = SchedulingPauseReason::new("lab-down-1").expect("a pause reason");
    let intent = PauseIntent {
        reason,
        instances: vec!["neutral.a".to_owned(), "neutral.b".to_owned()],
        known: BTreeMap::new(),
        drain_timeout_ms: 60_000,
    };

    let Err(refused) = hold::run_pause(
        &host,
        temp.path(),
        InstallLocation::Stop,
        &intent,
        &BTreeMap::new(),
        BTreeMap::new(),
        60_000,
        true,
    ) else {
        panic!("the pause step fails");
    };

    let refusal = &refused.refusal;
    assert_eq!(
        refusal.code().as_str(),
        "install_command_refused",
        "{refusal:?}"
    );
    assert_eq!(
        refusal.value("install_refusal"),
        Some(&json!("runtime_stop_failed")),
        "{refusal:?}"
    );
    assert_eq!(
        refusal.value("alias"),
        Some(&json!("neutral.b")),
        "{refusal:?}"
    );
    let [cause] = refusal.causes() else {
        panic!("one cause: {refusal:?}");
    };
    let cause = cause.outcome();
    assert_eq!(cause.code().as_str(), HELD_UNTIL, "{refusal:?}");
    assert_eq!(
        (cause.value("pause_reason"), cause.value("due_at_unix_ms")),
        (Some(&json!(HOLD)), Some(&json!(DEADLINE))),
        "{refusal:?}"
    );
    assert!(
        pauses(&host).is_empty(),
        "no pause was sent: {:?}",
        calls(&host)
    );
    assert!(refused.drained.is_empty(), "nothing drained");
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(host.runtime.pause_of("neutral.b").as_deref(), Some(HOLD));
}

#[test]
fn pause_expiry_down_never_borrows_a_pause_with_a_deadline() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "held-until", &host);
    host.runtime.pause_until("neutral.b", HOLD, DEADLINE);

    let (refused, exit) = rescue_line(&host, &root, "down", json!({}));

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "runtime_stop_failed",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "alias"), "neutral.b", "{refused}");
    assert_held_until_cause(&refused["outcome"]);
    // Nothing paused or closed; the other party's pause untouched.
    assert!(
        pauses(&host).is_empty(),
        "no pause was sent: {:?}",
        calls(&host)
    );
    assert!(host.runtime.running.get(), "nothing was closed");
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(host.runtime.pause_of("neutral.b").as_deref(), Some(HOLD));
}

#[test]
fn pause_expiry_an_added_instance_held_with_a_deadline_is_not_taken_as_paused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "added-held-until", &host);
    // The start that registers the added instance finds it held by another party with a deadline.
    host.runtime
        .pauses_at_start
        .borrow_mut()
        .push((ADDED.to_owned(), HOLD.to_owned()));
    host.runtime
        .deadlines_at_start
        .borrow_mut()
        .insert(ADDED.to_owned(), DEADLINE);

    let (line, exit) = add(&host, &root, ADDED, 2);

    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(top_value(&line, "install_refusal"), "post_check_failed");
    assert_eq!(top_value(&line, "alias"), ADDED);
    assert_held_until_cause(&line["outcome"]);
    let step = line["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["step"] == "pause_added"))
        .unwrap_or_else(|| panic!("the step pause_added: {line}"));
    assert_eq!(step["result"]["set"], json!(false), "{line}");
    assert!(step["result"].get("already_paused").is_none(), "{line}");
    assert!(
        !line["next"]["pause_added"].is_null(),
        "a pause by hand is named: {line}"
    );
    // The added instance was not paused by the command; the other party's pause stands.
    let prefix = format!("pause {ADDED} ");
    assert!(
        calls(&host)
            .iter()
            .all(|call| !call.starts_with(prefix.as_str())),
        "{:?}",
        calls(&host)
    );
    assert_eq!(host.runtime.pause_of(ADDED).as_deref(), Some(HOLD));
}
