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
//
// DECOUPLE B-1 (0.12.190; the coordinator's ruling 5 of 12-26; `contracts/install-cli.md`, "The
// post-start checks (INST-2)", the row `pauses`): what a deploy's checks after the new start do with
// a pause the close recorded (S0) that the new Runtime shows no more:
// - a takeover's hold whose deadline came between the close and the checks, or that its agent handed
//   back once the new Runtime was ready: the deploy is done, nothing rolled back, the row naming it
//   in `takeovers_gone` with whether its deadline had come;
// - any other pause, one with a takeover's reason but no deadline among them: the row fails and the
//   deploy is rolled back;
// - a takeover's hold still there: the row passes on equal pauses and names nothing.
// Fix round 1 (the coordinator's ruling after the review): a hold gone before its deadline is named
// at the top of the deploy's answer too (`takeovers_gone_early`), and what the new Runtime shows more
// or instead:
// - a takeover's hold on an instance S0 records no pause of and the operation did not hold, or in the
//   place of a takeover's hold S0 records that is gone: the deploy is done, nothing rolled back, the
//   row naming it in `takeovers_new`;
// - any other pause in the place of a takeover's hold that is gone, and a takeover's hold in the place
//   of a person's pause, a recording's or the operation's own: the row fails, naming none of them, and
//   the deploy is rolled back.
// In these the fake Runtime lifts a pause at its deadline on the fake clock (`lifts_at_deadline`).
//
// Since 0.12.197 (the coordinator's ruling of 12-28), the same row and the Runtime's own pause
// `takeover.running_out`, under which a battle handed back runs out and which ends by itself:
// - S0 records it and the new Runtime shows it no more, its deadline come while no Runtime ran or
//   the battle seen over once the new one was ready: the deploy is done, nothing rolled back, the
//   row naming it in `run_outs_gone` with whether its deadline had come;
// - it is still there: the row passes on equal pauses and names nothing;
// - a person's pause, or one of that reason without a deadline, gone beside it: the row fails for
//   these as before and the deploy is rolled back, the one that ran out named all the same and
//   expected no more;
// - in its place a takeover's hold: a new takeover's, the deploy done; a person's pause: one more
//   than expected, the row fails as on any instance S0 records no pause of.
// And where S0 records something else (the coordinator's second ruling of 12-28):
// - a takeover's hold, on two instances of one device, and the new Runtime shows that pause on both,
//   the takeover handed back with its battle on: the deploy is done, the row naming both takeover's
//   holds in `takeovers_handed_over`; a takeover's hold beside them that shows no pause at all is
//   judged by DECOUPLE B-1's rule above (`takeovers_gone`), as before;
// - a person's pause, now that pause, and a takeover's hold in whose place stands a pause of that
//   reason without a deadline: the row fails, naming neither, and the deploy is rolled back.

use super::fixture::{
    BuildSpec, C1, C2, FakeHost, FakeStart, TAG, code, live_root, run, tree, word, write_json,
};
use super::gate_421_inst5::{ADDED, add, calls, running, top_code, top_value};
use super::gate_513_b1_3b as removal;
use super::gate_place_unpause as placing;
use super::hold::{self, PauseIntent};
use super::host::Host;
use crate::agent_channel::Answer as Answered;
use crate::codes::InstallLocation;
use crate::rescue::{self, Context};
use actingcommand_contract::{SchedulingPauseReason, TAKEOVER_RUNNING_OUT_PAUSE_REASON};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::takeover::TAKEOVER_PREFIX;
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

/// The id of the takeover whose deadline is `deadline`, the reason of every pause it holds.
fn takeover_id(deadline: u64) -> String {
    format!("{TAKEOVER_PREFIX}{deadline}")
}

/// A root as [`deploy_root`] prepares it, its release a build that reads deadlines, its Runtime
/// running `aliases` and lifting a pause at its deadline on the fake clock.
fn taken_over_root(
    base: &Path,
    name: &str,
    host: &FakeHost,
    aliases: &[&str],
) -> (PathBuf, PathBuf) {
    let prepared = deploy_root(base, name, host, [2, 28]);
    host.runtime.boot(aliases);
    host.runtime.lifts_at_deadline.set(true);
    prepared
}

/// The starts asked of the fake Runtime, in order, by build.
fn spawns(host: &FakeHost) -> Vec<String> {
    calls(host)
        .into_iter()
        .filter(|call| call.starts_with("spawn "))
        .collect()
}

/// The row `pauses` of the new build's post-start checks as `line`, the answer of a deploy, lists
/// it.
fn pauses_row(line: &Value) -> Value {
    line["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["step"] == "start"))
        .and_then(|step| step["result"]["post_check"]["checks"].as_array())
        .and_then(|checks| checks.iter().find(|row| row["id"] == "pauses"))
        .cloned()
        .unwrap_or_else(|| panic!("the row pauses: {line}"))
}

/// The instance pauses S0 holds in the journal of the deploy `line` answers: as its close read them
/// just before it stopped the Runtime.
fn s0_pauses(root: &Path, line: &Value) -> Value {
    let id = top_value(line, "install_operation_id")
        .as_str()
        .unwrap_or_else(|| panic!("an operation id: {line}"));
    let bytes = fs::read(
        root.join("install")
            .join("operations")
            .join(format!("{id}.json")),
    )
    .expect("the journal");
    let journal: Value = serde_json::from_slice(&bytes).expect("journal JSON");
    journal["s0"]["pauses"]["instances"].clone()
}

/// `line` is a deploy of C2 done, C2 the one build started, and the pause of `neutral.a`, its own,
/// handed back; nothing was asked of `neutral.b`, which the takeover held.
#[track_caller]
fn assert_deployed(host: &FakeHost, line: &Value, exit: u8) {
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(line), "install_command_done", "{line}");
    assert_eq!(top_value(line, "commit_sha"), C2, "{line}");
    assert_eq!(spawns(host), [format!("spawn {C2}")], "nothing rolled back");
    assert_eq!(*host.runtime.build.borrow(), C2);
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    let asked = calls(host);
    assert!(
        !asked.iter().any(|call| call.contains("neutral.b")),
        "{asked:?}"
    );
}

/// `line` is a deploy of C2 whose new Runtime failed the row `pauses` alone: rolled back, C1 started
/// again, and no takeover's hold named by the row or at the top. The row.
#[track_caller]
fn assert_rolled_back(host: &FakeHost, line: &Value, exit: u8) -> Value {
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(line, "install_refusal"),
        "deploy_rolled_back",
        "{line}"
    );
    assert_eq!(line["failed_checks"], json!(["pauses"]), "{line}");
    let row = pauses_row(line);
    assert_eq!(row["result"], "fail", "{row}");
    for named in ["takeovers_gone", "takeovers_new"] {
        assert!(row["values"].get(named).is_none(), "{named}: {row}");
    }
    assert!(line.get("takeovers_gone_early").is_none(), "{line}");
    assert_eq!(
        spawns(host),
        [format!("spawn {C2}"), format!("spawn {C1}")],
        "the previous build started again"
    );
    assert_eq!(*host.runtime.build.borrow(), C1);
    row
}

/// The next start that comes ready shows `alias` paused with `reason`, whatever it held, and with
/// `deadline` when there is one, before anyone reads its status.
fn paused_when_ready(host: &FakeHost, alias: &str, reason: &str, deadline: Option<u64>) {
    host.runtime
        .pauses_at_start
        .borrow_mut()
        .push((alias.to_owned(), reason.to_owned()));
    if let Some(deadline) = deadline {
        host.runtime
            .deadlines_at_start
            .borrow_mut()
            .insert(alias.to_owned(), deadline);
    }
}

// Expired on the way: the close still reads the takeover's hold, and its deadline comes while the new
// build starts, so that its Runtime does not hold it.
#[test]
fn pause_expiry_a_takeover_whose_deadline_comes_during_a_deploy_does_not_roll_it_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) =
        taken_over_root(temp.path(), "expired", &host, &["neutral.a", "neutral.b"]);
    // A minute ahead: past everything before the close, which moves the fake clock a millisecond per
    // read, and before the new build is ready, two minutes after its spawn.
    let deadline = host.now_unix_ms() + 60_000;
    let id = takeover_id(deadline);
    host.runtime.pause_until("neutral.b", &id, deadline);
    host.runtime
        .starts
        .borrow_mut()
        .push_back(FakeStart::Ready { after_ms: 120_000 });

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(
        s0_pauses(&root, &deployed),
        json!([{"alias": "neutral.b", "reason": id, "revision": 1,
            "expires_at_unix_ms": deadline}]),
        "the close read the hold and its deadline: {deployed}"
    );
    assert_eq!(host.runtime.pause_of("neutral.b"), None, "it ended itself");
    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(
        row["values"]["takeovers_gone"],
        json!([{"alias": "neutral.b", "reason": id, "expires_at_unix_ms": deadline,
            "expired": true}]),
        "{row}"
    );
    assert!(
        deployed.get("takeovers_gone_early").is_none(),
        "it ended at its deadline: {deployed}"
    );
    assert_deployed(&host, &deployed, exit);
}

// Handed back on the way: the new Runtime restored the takeover's hold, and its agent hands it back
// once that Runtime is ready, before the checks read its status.
#[test]
fn pause_expiry_a_takeover_handed_back_before_a_deploys_checks_does_not_roll_it_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "handed-back",
        &host,
        &["neutral.a", "neutral.b"],
    );
    let deadline = host.now_unix_ms() + 3_600_000;
    let id = takeover_id(deadline);
    host.runtime.pause_until("neutral.b", &id, deadline);
    host.runtime
        .lifted_when_ready
        .borrow_mut()
        .push("neutral.b".to_owned());

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(host.runtime.pause_of("neutral.b"), None, "handed back");
    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(
        row["values"]["takeovers_gone"],
        json!([{"alias": "neutral.b", "reason": id, "expires_at_unix_ms": deadline,
            "expired": false}]),
        "{row}"
    );
    assert_eq!(
        deployed["takeovers_gone_early"], row["values"]["takeovers_gone"],
        "named at the top too: {deployed}"
    );
    assert_deployed(&host, &deployed, exit);
}

// Any other pause gone in the same moment rolls the deploy back as before, and is named by no
// `takeovers_gone`: a person's, and one that has a takeover's reason but no deadline.
#[test]
fn pause_expiry_another_partys_pause_gone_before_a_deploys_checks_still_rolls_it_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "resumed",
        &host,
        &["neutral.a", "neutral.b", "neutral.c"],
    );
    let id = takeover_id(host.now_unix_ms() + 3_600_000);
    host.runtime.pause_as("neutral.b", "operator");
    host.runtime.pause_as("neutral.c", &id);
    host.runtime
        .lifted_when_ready
        .borrow_mut()
        .extend(["neutral.b".to_owned(), "neutral.c".to_owned()]);

    let (refused, exit) = deploy(&host, &root, &release);

    let row = assert_rolled_back(&host, &refused, exit);
    assert_eq!(row["values"]["expected"]["neutral.b"], "operator", "{row}");
    assert_eq!(row["values"]["expected"]["neutral.c"], json!(id), "{row}");
}

// Replaced on the way: the takeover's hold is gone and another pause stands in its place, a person's
// or one that has a takeover's reason but no deadline: no takeover's, so the row fails as before.
#[test]
fn pause_expiry_another_pause_in_a_takeovers_place_still_rolls_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "replaced",
        &host,
        &["neutral.a", "neutral.b", "neutral.c"],
    );
    let deadline = host.now_unix_ms() + 3_600_000;
    let id = takeover_id(deadline);
    let endless = takeover_id(deadline + 3_600_000);
    host.runtime.pause_until("neutral.b", &id, deadline);
    host.runtime.pause_until("neutral.c", &id, deadline);
    paused_when_ready(&host, "neutral.b", "operator", None);
    paused_when_ready(&host, "neutral.c", &endless, None);

    let (refused, exit) = deploy(&host, &root, &release);

    let row = assert_rolled_back(&host, &refused, exit);
    let (expected, actual) = (&row["values"]["expected"], &row["values"]["actual"]);
    assert_eq!(expected["neutral.b"], json!(id), "{row}");
    assert_eq!(expected["neutral.c"], json!(id), "{row}");
    assert_eq!(actual["neutral.b"], "operator", "{row}");
    assert_eq!(actual["neutral.c"], json!(endless), "{row}");
}

// Taken over on the way: once the new Runtime is ready, before the checks read its status, an agent
// takes over neutral.b, which had no pause when the close read them (its earlier takeover ended while
// the operation's hold waited for the queued request of neutral.a), and neutral.c, whose takeover the
// close still read and which was handed back before its deadline.
#[test]
fn pause_expiry_a_new_takeover_at_a_deploys_checks_does_not_roll_it_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "taken-again",
        &host,
        &["neutral.a", "neutral.b", "neutral.c"],
    );
    // A minute ahead: past the hold's first read, which so leaves neutral.b alone, and half a minute
    // before the queue of neutral.a clears, so before the close.
    let now = host.now_unix_ms();
    let (soon, ahead, later) = (now + 60_000, now + 3_600_000, now + 7_200_000);
    let (standing, again) = (takeover_id(ahead), takeover_id(later));
    host.runtime
        .pause_until("neutral.b", &takeover_id(soon), soon);
    host.runtime.pause_until("neutral.c", &standing, ahead);
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("neutral.a".to_owned(), now + 90_000);
    paused_when_ready(&host, "neutral.b", &again, Some(later));
    paused_when_ready(&host, "neutral.c", &again, Some(later));

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(
        s0_pauses(&root, &deployed),
        json!([{"alias": "neutral.c", "reason": standing, "revision": 2,
            "expires_at_unix_ms": ahead}]),
        "the close read no pause of neutral.b: {deployed}"
    );
    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert!(
        row["values"]["expected"].get("neutral.b").is_none(),
        "neither S0's nor the operation's hold: {row}"
    );
    assert_eq!(
        row["values"]["takeovers_new"],
        json!([
            {"alias": "neutral.b", "reason": again, "expires_at_unix_ms": later},
            {"alias": "neutral.c", "reason": again, "expires_at_unix_ms": later},
        ]),
        "{row}"
    );
    assert_eq!(
        row["values"]["takeovers_gone"],
        json!([{"alias": "neutral.c", "reason": standing, "expires_at_unix_ms": ahead,
            "expired": false}]),
        "{row}"
    );
    assert_eq!(
        deployed["takeovers_gone_early"], row["values"]["takeovers_gone"],
        "{deployed}"
    );
    assert_deployed(&host, &deployed, exit);
    for alias in ["neutral.b", "neutral.c"] {
        assert_eq!(
            host.runtime.pause_of(alias).as_deref(),
            Some(again.as_str()),
            "{alias} is the new takeover's"
        );
        assert_eq!(host.runtime.deadline_of(alias), Some(later), "{alias}");
    }
}

// A takeover's hold where another pause was: the operation's own hold (neutral.a), a person's pause
// and a recording's are each lost, whatever stands in their place, so the row fails as before.
#[test]
fn pause_expiry_a_takeover_in_another_pauses_place_still_rolls_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "overtaken",
        &host,
        &["neutral.a", "neutral.b", "neutral.c"],
    );
    let recording = "lab-record-1700000000000";
    host.runtime.pause_as("neutral.b", "operator");
    host.runtime.pause_as("neutral.c", recording);
    let deadline = host.now_unix_ms() + 3_600_000;
    let id = takeover_id(deadline);
    for alias in ["neutral.a", "neutral.b", "neutral.c"] {
        paused_when_ready(&host, alias, &id, Some(deadline));
    }

    let (refused, exit) = deploy(&host, &root, &release);

    let row = assert_rolled_back(&host, &refused, exit);
    let expected = &row["values"]["expected"];
    assert!(
        expected["neutral.a"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("lab-deploy-")),
        "{row}"
    );
    assert_eq!(expected["neutral.b"], "operator", "{row}");
    assert_eq!(expected["neutral.c"], recording, "{row}");
    assert_eq!(
        row["values"]["actual"],
        json!({"neutral.a": id, "neutral.b": id, "neutral.c": id}),
        "{row}"
    );
}

// Neither: the takeover's hold is restored with its deadline still ahead, and the row judges equal
// pauses as before, naming nothing.
#[test]
fn pause_expiry_a_takeover_still_held_at_a_deploys_checks_is_expected_and_not_noted() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "still-held",
        &host,
        &["neutral.a", "neutral.b"],
    );
    let deadline = host.now_unix_ms() + 3_600_000;
    let id = takeover_id(deadline);
    host.runtime.pause_until("neutral.b", &id, deadline);

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some(id.as_str()),
        "still held"
    );
    assert_eq!(host.runtime.deadline_of("neutral.b"), Some(deadline));
    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(row["values"]["expected"]["neutral.b"], json!(id), "{row}");
    assert_eq!(row["values"]["actual"], row["values"]["expected"], "{row}");
    for named in ["takeovers_gone", "takeovers_new"] {
        assert!(row["values"].get(named).is_none(), "{named}: {row}");
    }
    assert!(deployed.get("takeovers_gone_early").is_none(), "{deployed}");
    assert_deployed(&host, &deployed, exit);
}

// Ran out on the way: the close reads two of the Runtime's own pauses of a battle that runs out; the
// deadline of neutral.b comes while the new build starts, so that its Runtime does not restore it, and
// the battle of neutral.c is seen over once that Runtime is ready, before the checks.
#[test]
fn pause_expiry_a_battle_that_ran_out_during_a_deploy_does_not_roll_it_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "ran-out",
        &host,
        &["neutral.a", "neutral.b", "neutral.c"],
    );
    let now = host.now_unix_ms();
    let (soon, ahead) = (now + 60_000, now + 3_600_000);
    host.runtime
        .pause_until("neutral.b", TAKEOVER_RUNNING_OUT_PAUSE_REASON, soon);
    host.runtime
        .pause_until("neutral.c", TAKEOVER_RUNNING_OUT_PAUSE_REASON, ahead);
    host.runtime
        .starts
        .borrow_mut()
        .push_back(FakeStart::Ready { after_ms: 120_000 });
    host.runtime
        .lifted_when_ready
        .borrow_mut()
        .push("neutral.c".to_owned());

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(
        s0_pauses(&root, &deployed),
        json!([
            {"alias": "neutral.b", "reason": TAKEOVER_RUNNING_OUT_PAUSE_REASON, "revision": 1,
                "expires_at_unix_ms": soon},
            {"alias": "neutral.c", "reason": TAKEOVER_RUNNING_OUT_PAUSE_REASON, "revision": 2,
                "expires_at_unix_ms": ahead},
        ]),
        "the close read both: {deployed}"
    );
    for alias in ["neutral.b", "neutral.c"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}: it ended");
    }
    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(
        row["values"]["run_outs_gone"],
        json!([
            {"alias": "neutral.b", "expires_at_unix_ms": soon, "expired": true},
            {"alias": "neutral.c", "expires_at_unix_ms": ahead, "expired": false},
        ]),
        "{row}"
    );
    for named in ["takeovers_gone", "takeovers_new"] {
        assert!(row["values"].get(named).is_none(), "{named}: {row}");
    }
    assert_deployed(&host, &deployed, exit);
}

// Neither: the pause is restored with its deadline still ahead, and the row judges equal pauses as
// before, naming nothing.
#[test]
fn pause_expiry_a_battle_still_running_out_at_a_deploys_checks_is_expected_and_not_noted() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) =
        taken_over_root(temp.path(), "runs-out", &host, &["neutral.a", "neutral.b"]);
    let deadline = host.now_unix_ms() + 3_600_000;
    host.runtime
        .pause_until("neutral.b", TAKEOVER_RUNNING_OUT_PAUSE_REASON, deadline);

    let (deployed, exit) = deploy(&host, &root, &release);

    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
        "still there"
    );
    assert_eq!(host.runtime.deadline_of("neutral.b"), Some(deadline));
    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(
        row["values"]["expected"]["neutral.b"], TAKEOVER_RUNNING_OUT_PAUSE_REASON,
        "{row}"
    );
    assert_eq!(row["values"]["actual"], row["values"]["expected"], "{row}");
    assert!(row["values"].get("run_outs_gone").is_none(), "{row}");
    assert_deployed(&host, &deployed, exit);
}

// Each for itself: beside a pause that ran out (neutral.b) a person's (neutral.c) and one of its reason
// without a deadline (neutral.d), which is no pause of the Runtime's, are gone too. They fail the row as
// before; the one that ran out does not, and is named.
#[test]
fn pause_expiry_another_pause_gone_beside_a_battle_that_ran_out_still_rolls_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "beside",
        &host,
        &["neutral.a", "neutral.b", "neutral.c", "neutral.d"],
    );
    let deadline = host.now_unix_ms() + 3_600_000;
    host.runtime
        .pause_until("neutral.b", TAKEOVER_RUNNING_OUT_PAUSE_REASON, deadline);
    host.runtime.pause_as("neutral.c", "operator");
    host.runtime
        .pause_as("neutral.d", TAKEOVER_RUNNING_OUT_PAUSE_REASON);
    host.runtime.lifted_when_ready.borrow_mut().extend([
        "neutral.b".to_owned(),
        "neutral.c".to_owned(),
        "neutral.d".to_owned(),
    ]);

    let (refused, exit) = deploy(&host, &root, &release);

    let row = assert_rolled_back(&host, &refused, exit);
    let expected = &row["values"]["expected"];
    assert_eq!(expected["neutral.c"], "operator", "{row}");
    assert_eq!(
        expected["neutral.d"], TAKEOVER_RUNNING_OUT_PAUSE_REASON,
        "{row}"
    );
    assert!(expected.get("neutral.b").is_none(), "{row}");
    assert_eq!(
        row["values"]["run_outs_gone"],
        json!([{"alias": "neutral.b", "expires_at_unix_ms": deadline, "expired": false}]),
        "{row}"
    );
}

// Taken over on the way: an agent takes the application whose battle ran out over once the new Runtime is
// ready, a new takeover as on any instance nothing was expected of.
#[test]
fn pause_expiry_a_takeover_in_the_place_of_a_battle_that_ran_out_does_not_roll_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "taken-over",
        &host,
        &["neutral.a", "neutral.b"],
    );
    let now = host.now_unix_ms();
    let (deadline, later) = (now + 3_600_000, now + 7_200_000);
    let id = takeover_id(later);
    host.runtime
        .pause_until("neutral.b", TAKEOVER_RUNNING_OUT_PAUSE_REASON, deadline);
    paused_when_ready(&host, "neutral.b", &id, Some(later));

    let (deployed, exit) = deploy(&host, &root, &release);

    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(
        row["values"]["run_outs_gone"],
        json!([{"alias": "neutral.b", "expires_at_unix_ms": deadline, "expired": false}]),
        "{row}"
    );
    assert_eq!(
        row["values"]["takeovers_new"],
        json!([{"alias": "neutral.b", "reason": id, "expires_at_unix_ms": later}]),
        "{row}"
    );
    assert_deployed(&host, &deployed, exit);
}

// A person's pause in its place is one more than expected, as on any instance: the row fails.
#[test]
fn pause_expiry_a_persons_pause_in_the_place_of_a_battle_that_ran_out_still_rolls_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "paused-by-hand",
        &host,
        &["neutral.a", "neutral.b"],
    );
    let deadline = host.now_unix_ms() + 3_600_000;
    host.runtime
        .pause_until("neutral.b", TAKEOVER_RUNNING_OUT_PAUSE_REASON, deadline);
    paused_when_ready(&host, "neutral.b", "operator", None);

    let (refused, exit) = deploy(&host, &root, &release);

    let row = assert_rolled_back(&host, &refused, exit);
    assert!(
        row["values"]["expected"].get("neutral.b").is_none(),
        "{row}"
    );
    assert_eq!(row["values"]["actual"]["neutral.b"], "operator", "{row}");
}

// Handed back on the way with the battle still on: once the new Runtime is ready, before the checks, its
// own pause stands in the place of the takeover's hold on both instances of the device. The takeover of
// neutral.d, handed back with no battle on, shows no pause: DECOUPLE B-1's rule, as before.
#[test]
fn pause_expiry_a_takeover_handed_over_with_its_battle_on_does_not_roll_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "handed-over",
        &host,
        &["neutral.a", "neutral.b", "neutral.c", "neutral.d"],
    );
    let now = host.now_unix_ms();
    let (deadline, other, run_out) = (now + 3_600_000, now + 5_400_000, now + 7_200_000);
    let (id, other_id) = (takeover_id(deadline), takeover_id(other));
    host.runtime.pause_until("neutral.b", &id, deadline);
    host.runtime.pause_until("neutral.c", &id, deadline);
    host.runtime.pause_until("neutral.d", &other_id, other);
    for alias in ["neutral.b", "neutral.c"] {
        paused_when_ready(
            &host,
            alias,
            TAKEOVER_RUNNING_OUT_PAUSE_REASON,
            Some(run_out),
        );
    }
    host.runtime
        .lifted_when_ready
        .borrow_mut()
        .push("neutral.d".to_owned());

    let (deployed, exit) = deploy(&host, &root, &release);

    let row = pauses_row(&deployed);
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(
        row["values"]["takeovers_handed_over"],
        json!([
            {"alias": "neutral.b", "reason": id, "expires_at_unix_ms": deadline},
            {"alias": "neutral.c", "reason": id, "expires_at_unix_ms": deadline},
        ]),
        "{row}"
    );
    assert_eq!(
        row["values"]["takeovers_gone"],
        json!([{"alias": "neutral.d", "reason": other_id, "expires_at_unix_ms": other,
            "expired": false}]),
        "the one that shows no pause, by the rule of before: {row}"
    );
    for named in ["takeovers_new", "run_outs_gone"] {
        assert!(row["values"].get(named).is_none(), "{named}: {row}");
    }
    assert_deployed(&host, &deployed, exit);
    for alias in ["neutral.b", "neutral.c"] {
        assert_eq!(
            host.runtime.pause_of(alias).as_deref(),
            Some(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
            "{alias} runs out"
        );
        assert_eq!(host.runtime.deadline_of(alias), Some(run_out), "{alias}");
    }
}

// The same pause where no takeover was: in the place of a person's (neutral.b), that pause is lost; and a
// pause of its reason without a deadline (neutral.c), which the Runtime never sets, is no takeover's
// successor. Each stays expected as S0 recorded it, and the row fails.
#[test]
fn pause_expiry_a_battle_running_out_in_a_persons_pauses_place_still_rolls_a_deploy_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = taken_over_root(
        temp.path(),
        "no-successor",
        &host,
        &["neutral.a", "neutral.b", "neutral.c"],
    );
    let now = host.now_unix_ms();
    let (deadline, run_out) = (now + 3_600_000, now + 7_200_000);
    let id = takeover_id(deadline);
    host.runtime.pause_as("neutral.b", "operator");
    host.runtime.pause_until("neutral.c", &id, deadline);
    paused_when_ready(
        &host,
        "neutral.b",
        TAKEOVER_RUNNING_OUT_PAUSE_REASON,
        Some(run_out),
    );
    paused_when_ready(&host, "neutral.c", TAKEOVER_RUNNING_OUT_PAUSE_REASON, None);

    let (refused, exit) = deploy(&host, &root, &release);

    let row = assert_rolled_back(&host, &refused, exit);
    let (expected, actual) = (&row["values"]["expected"], &row["values"]["actual"]);
    assert_eq!(expected["neutral.b"], "operator", "{row}");
    assert_eq!(expected["neutral.c"], json!(id), "{row}");
    for alias in ["neutral.b", "neutral.c"] {
        assert_eq!(actual[alias], TAKEOVER_RUNNING_OUT_PAUSE_REASON, "{row}");
    }
    for named in ["takeovers_handed_over", "run_outs_gone"] {
        assert!(row["values"].get(named).is_none(), "{named}: {row}");
    }
}
