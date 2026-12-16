// SPDX-License-Identifier: AGPL-3.0-only

// PAUSE-EXPIRY (`contracts/scheduling-pause.md`, "Persistence and expiry", "The Lab's holds and a
// pause with a deadline"). Fix round 2 (the coordinator's rule, in place of fix round 1's "never
// borrowed"): what the rescue module's hold does with another party's pause that has a deadline
// is its operation's:
// - borrowed, done as with another party's pause without a deadline, never released, the pause
//   and its deadline as they were: `down`; a deploy of a build whose Runtime declares
//   `runtime-client` up to 28 or later; a configuration commit that restarts the Runtime
//   (`instance add`);
// - refused before anything is paused or recorded, `runtime_stop_failed` naming every application
//   held so (`aliases`, `count`), one cause `scheduling_pause_held_until_deadline` per application
//   (its `alias`, its pause's reason and deadline), nothing changed: the pause step that finds such
//   a pause on an application of its intent since S0; a deploy of a build whose Runtime declares
//   `runtime-client` below 28 (both applications held: both named); a placement (only the
//   applications bound to the bundle's game count); an instance remove (only the one removed).
// On the fake host of `fixture.rs` and its fake Runtime, whose status shows a pause with a deadline
// as a Runtime of `runtime-client` 28 shows it on the module's connection. No device, no emulator,
// no sleep.

use super::fixture::{
    BuildSpec, C1, C2, FakeHost, TAG, code, live_root, run, tree, word, write_json,
};
use super::gate_421_inst5::{ADDED, add, calls, running, top_code, top_value};
use super::gate_513_b1_3b as removal;
use super::gate_place_unpause as placing;
use super::hold::{self, PauseIntent};
use super::host::Host;
use crate::agent_channel::Answer as Answered;
use crate::codes::InstallLocation;
use crate::rescue::{self, Context};
use actingcommand_contract::SchedulingPauseReason;
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Another party's hold that ends by itself, its deadline, and a later one.
const HOLD: &str = "agent.hold";
const DEADLINE: u64 = 1_700_000_060_000;
const LATER: u64 = 1_700_000_120_000;
/// The code a refused hold's causes carry.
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

/// `line` refused `runtime_stop_failed` naming `held`, each application with its deadline, and
/// carries one cause `scheduling_pause_held_until_deadline` per application with [`HOLD`] and that
/// deadline.
#[track_caller]
fn assert_refused_naming(line: &Value, held: &[(&str, u64)]) {
    let text = line.to_string();
    let aliases = held.iter().map(|(alias, _)| *alias).collect::<Vec<_>>();
    assert!(
        text.contains("\"install_refusal\":\"runtime_stop_failed\""),
        "the refusal: {line}"
    );
    assert!(
        text.contains(&format!("\"aliases\":{}", json!(aliases))),
        "every application held so is named: {line}"
    );
    assert_eq!(
        text.matches(&format!("\"{HELD_UNTIL}\"")).count(),
        held.len(),
        "one cause per application: {line}"
    );
    for (alias, deadline) in held {
        assert!(
            text.contains(&format!("\"alias\":\"{alias}\""))
                && text.contains(&format!("\"due_at_unix_ms\":{deadline}")),
            "the cause of {alias}: {line}"
        );
    }
    assert!(
        text.contains(&format!("\"pause_reason\":\"{HOLD}\"")),
        "the causes' reason: {line}"
    );
}

/// The calls of the fake Runtime that pause an instance.
fn pauses(host: &FakeHost) -> Vec<String> {
    calls(host)
        .into_iter()
        .filter(|call| call.starts_with("pause "))
        .collect()
}

/// `alias` is still held by [`HOLD`] until `deadline`, and the operation asked nothing of it.
#[track_caller]
fn assert_untouched(host: &FakeHost, alias: &str, deadline: u64) {
    assert_eq!(
        host.runtime.pause_of(alias).as_deref(),
        Some(HOLD),
        "{alias}"
    );
    assert_eq!(host.runtime.deadline_of(alias), Some(deadline), "{alias}");
    let asked = calls(host);
    let (paused, resumed) = (format!("pause {alias} "), format!("resume {alias}"));
    assert!(
        !asked
            .iter()
            .any(|call| call.starts_with(&paused) || call.starts_with(&resumed)),
        "nothing asked of {alias}: {asked:?}"
    );
}

/// A root whose live build is C1 (adopted), with the release folder of C2 beside it, whose two
/// manifests declare `runtime-client` `client` (the release-facts file in the folder), and a start of
/// C1 logged after the adopt, as `gate_434_lab3`'s `prepared` leaves it.
fn deploy_root(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> (PathBuf, PathBuf) {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let release = base.join(format!("{name}-release"));
    let mut target = BuildSpec::new(C2);
    for half in [&mut target.runtime, &mut target.tools] {
        half.speaks["runtime-client"] = json!(client);
    }
    target.write_release(&release);
    write_json(&release.join("release-facts.json"), &target.facts(&release));
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 900, "import_ms": 0,
        "timeout_ms": 600_000}});
    let at = host.now_unix_ms();
    fs::write(
        root.join(format!("actingd-{at}.log")),
        format!("OUTCOME actingd: {open}\n"),
    )
    .expect("the previous build's start log");
    (root, release)
}

/// `deploy` of [`TAG`] from `release` on `root`.
fn deploy(host: &FakeHost, root: &Path, release: &Path) -> (Value, u8) {
    rescue_line(
        host,
        root,
        "deploy",
        json!({"target": TAG, "dir": word(release)}),
    )
}

// Refused: the pause step finds an application of its intent held with a deadline since S0.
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
        (refusal.value("aliases"), refusal.value("count")),
        (Some(&json!(["neutral.b"])), Some(&json!(1))),
        "{refusal:?}"
    );
    let [cause] = refusal.causes() else {
        panic!("one cause: {refusal:?}");
    };
    let cause = cause.outcome();
    assert_eq!(cause.code().as_str(), HELD_UNTIL, "{refusal:?}");
    assert_eq!(
        (
            cause.value("alias"),
            cause.value("pause_reason"),
            cause.value("due_at_unix_ms")
        ),
        (
            Some(&json!("neutral.b")),
            Some(&json!(HOLD)),
            Some(&json!(DEADLINE))
        ),
        "{refusal:?}"
    );
    assert!(
        pauses(&host).is_empty(),
        "no pause was sent: {:?}",
        calls(&host)
    );
    assert!(refused.drained.is_empty(), "nothing drained");
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_untouched(&host, "neutral.b", DEADLINE);
}

// Borrowed: `down` stops the Runtime anyway.
#[test]
fn pause_expiry_down_borrows_a_pause_with_a_deadline_and_never_releases_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "down-held", &host);
    host.runtime.pause_until("neutral.b", HOLD, DEADLINE);

    let (down, exit) = rescue_line(&host, &root, "down", json!({}));

    assert_eq!(exit, 0, "{down}");
    assert_eq!(top_code(&down), "install_command_done", "{down}");
    assert_eq!(top_value(&down, "operation"), "install_stop", "{down}");
    assert!(!host.runtime.running.get(), "the Runtime was closed");
    let own = down["hold"]["reason"].as_str().expect("the hold's reason");
    assert_eq!(host.runtime.pause_of("neutral.a").as_deref(), Some(own));
    assert_untouched(&host, "neutral.b", DEADLINE);
}

// Borrowed: a deploy of a build that reads deadlines (`runtime-client` up to 28).
#[test]
fn pause_expiry_a_deploy_to_a_build_that_reads_deadlines_borrows_the_pause() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = deploy_root(temp.path(), "reads", &host, [2, 28]);
    host.runtime.boot(&["neutral.a", "neutral.b"]);
    host.runtime.pause_until("neutral.b", HOLD, DEADLINE);

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(exit, 0, "{deployed}");
    assert_eq!(top_code(&deployed), "install_command_done", "{deployed}");
    assert_eq!(top_value(&deployed, "commit_sha"), C2, "{deployed}");
    assert!(
        calls(&host).contains(&format!("spawn {C2}")),
        "{:?}",
        calls(&host)
    );
    // The hold's own pause handed back; the other party's pause as it was.
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_untouched(&host, "neutral.b", DEADLINE);
}

// Refused: a deploy of a build that does not read deadlines would restore them without one; both
// applications held so are named.
#[test]
fn pause_expiry_a_deploy_to_a_build_that_does_not_read_deadlines_is_refused_naming_each_instance() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = deploy_root(temp.path(), "older", &host, [2, 27]);
    host.runtime.boot(&["neutral.a", "neutral.b"]);
    host.runtime.pause_until("neutral.a", HOLD, DEADLINE);
    host.runtime.pause_until("neutral.b", HOLD, LATER);

    let (refused, exit) = deploy(&host, &root, &release);

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_refused_naming(&refused, &[("neutral.a", DEADLINE), ("neutral.b", LATER)]);
    // Nothing changed: nothing paused, closed or started, both pauses as they were.
    let asked = calls(&host);
    assert!(pauses(&host).is_empty(), "{asked:?}");
    assert!(
        !asked
            .iter()
            .any(|call| call.as_str() == "shutdown" || call.starts_with("spawn ")),
        "{asked:?}"
    );
    assert!(host.runtime.running.get(), "the Runtime still runs");
    assert_untouched(&host, "neutral.a", DEADLINE);
    assert_untouched(&host, "neutral.b", LATER);
}

// Borrowed: a configuration commit that restarts the Runtime (`instance add`).
#[test]
fn pause_expiry_an_instance_add_borrows_a_pause_with_a_deadline() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "added-held", &host);
    host.runtime.pause_until("neutral.b", HOLD, DEADLINE);

    let (line, exit) = add(&host, &root, ADDED, 2);

    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(top_value(&line, "alias"), ADDED, "{line}");
    assert!(
        calls(&host).iter().any(|call| call.starts_with("spawn ")),
        "the Runtime was restarted: {:?}",
        calls(&host)
    );
    assert_untouched(&host, "neutral.b", DEADLINE);
}

// Refused: a placement, by a pause with a deadline on one of the applications bound to its game.
#[test]
fn pause_expiry_a_placement_is_refused_by_a_pause_with_a_deadline_on_its_instances() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = placing::prepared(temp.path(), "place-held", &host);
    let unchanged = tree(&game_root);
    placing::boot(&host, &["neutral.a", "neutral.b"]);
    host.runtime.pause_until("neutral.b", HOLD, DEADLINE);
    let zip = temp.path().join("neutral-held.zip");
    placing::write_bundle(&zip);

    let (refused, exit) = placing::place(&host, &root, &zip);

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_refused_naming(&refused, &[("neutral.b", DEADLINE)]);
    assert!(
        pauses(&host).is_empty(),
        "no pause was sent: {:?}",
        calls(&host)
    );
    assert_eq!(tree(&game_root), unchanged, "nothing was placed");
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_untouched(&host, "neutral.b", DEADLINE);
}

// Refused: an instance remove, by a pause with a deadline on the application it removes.
#[test]
fn pause_expiry_an_instance_remove_is_refused_by_a_pause_with_a_deadline_on_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = removal::running(temp.path(), "remove-held", &host, removal::APPLIES);
    host.runtime.pause_until(removal::TARGET, HOLD, DEADLINE);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");

    let (refused, exit) = removal::remove(&host, &root);

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_refused_naming(&refused, &[(removal::TARGET, DEADLINE)]);
    assert!(
        pauses(&host).is_empty(),
        "no pause was sent: {:?}",
        calls(&host)
    );
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes,
        "the configuration as it was"
    );
    assert_untouched(&host, removal::TARGET, DEADLINE);
}
