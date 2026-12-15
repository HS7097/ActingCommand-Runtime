// SPDX-License-Identifier: AGPL-3.0-only

// Who asked for the shutdown a formal close followed (contracts/runtime-watchdog.md, "Exit
// codes"; contracts/runtime-interface.md, "Who asked for an accepted shutdown"): with a formal
// close, `status` reads the last `runtime_shutdown_accepted` line of the closed owner's own log,
// the one F read the terminal outcome from, into `last_shutdown`. No line, an earlier owner's
// line or a live Runtime is no member; a line with a value missing or outside its words is no
// member and one attention outcome. The decision is the same in every case. Fixture state roots
// and logs with fixed times, read by the observation `status` reads.

use super::decide::{self, Decision, Journal, LiveOwner, Observed, OwnerLock, OwnerRecord, Stage};
use super::observe;
use super::state::WatchdogState;
use crate::codes::ActingctlCode;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{ChannelVia, EventActor, EventSource, RuntimeChannel};
use actingcommand_runtime_host::HostCode;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;

const T0: u64 = 1_800_000_000_000;
/// #411 A66: the start window by default; only the live row reads a live owner.
const START_WINDOW_MS: u64 = 900_000;
/// The accepted request's id and the time of its record.
const REQUEST: &str = "request_0123456789abcdef0123456789abcdef";
const ASKED_AT: u64 = T0 + 9_000;

/// actingd's daemon lines of one outcome envelope: its developer line and its `OUTCOME actingd:`
/// line.
fn daemon_lines(level: &str, envelope: &Value) -> String {
    format!(
        "{level} actingd: {}\nOUTCOME actingd: {envelope}\n",
        envelope["code"].as_str().expect("the envelope's code")
    )
}

/// An info envelope of `code` with `values`, as a log holds it.
fn info(code: &str, values: Value) -> Value {
    json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": code,
        "category": "info",
        "values": values,
    })
}

/// The `runtime_shutdown_accepted` line as actingd writes it: the Runtime's own code and keys,
/// in the full envelope; `binding` is the channel the door tagged the request with and its via.
fn accepted(
    source: EventSource,
    actor: EventActor,
    binding: Option<(RuntimeChannel, Option<ChannelVia>)>,
) -> String {
    let mut line = Outcome::new(HostCode::RuntimeShutdownAccepted)
        .source(source)
        .actor(actor)
        .request_id(REQUEST)
        .at_unix_ms(ASKED_AT);
    if let Some((channel, via)) = binding {
        line = line.channel(channel);
        if let Some(via) = via {
            line = line.via(via);
        }
    }
    let envelope =
        serde_json::to_value(line.envelope(Detail::Full)).expect("the accepted line's envelope");
    daemon_lines("INFO", &envelope)
}

/// The values of a whole accepted line, written by hand, for the broken ones.
fn accepted_values() -> Value {
    json!({
        "source": "lab",
        "actor": "lab",
        "channel": "lab",
        "via": "ui",
        "request_id": REQUEST,
        "at_unix_ms": ASKED_AT,
    })
}

/// A log of a Runtime that ran and stopped when asked: `ledger_opened`, the lines `accepted`
/// (none when empty) and `runtime_stopped`, its terminal outcome.
fn stopped_log(accepted: &str) -> String {
    format!(
        "{}{accepted}{}",
        daemon_lines("INFO", &info("ledger_opened", json!({}))),
        daemon_lines("INFO", &info("runtime_stopped", json!({})))
    )
}

/// A state root and a log directory with fixed modification times.
struct Fixture {
    _temp: TempDir,
    state: PathBuf,
    logs: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().expect("tempdir");
        let state = temp.path().join("state");
        let logs = temp.path().join("logs");
        fs::create_dir_all(&state).expect("state root");
        fs::create_dir_all(&logs).expect("log directory");
        Self {
            _temp: temp,
            state,
            logs,
        }
    }

    /// The owner journal: per owner `(epoch, started, closed)` a start record and a close record
    /// (a close without `closed_at_unix_ms` when `closed` is `None`); the file is last modified
    /// at the last close.
    fn journal(&self, owners: &[(&str, u64, Option<u64>)]) {
        let mut text = String::new();
        let mut modified = 0;
        for (index, (epoch, started, closed)) in owners.iter().enumerate() {
            let pid = 100 + u32::try_from(index).expect("owner index");
            for active in [true, false] {
                let closed_at = if active { None } else { *closed };
                text.push_str(
                    &json!({
                        "schema_version": "actingcommand.runtime-owner.v2",
                        "revision": 2 * index + usize::from(!active) + 1,
                        "owner_epoch": epoch,
                        "pid": pid,
                        "started_at_unix_ms": started,
                        "active": active,
                        "active_instances": [],
                        "closed_at_unix_ms": closed_at,
                        "resource_disposition": if active { "in_use" } else { "none" },
                    })
                    .to_string(),
                );
                text.push('\n');
            }
            modified = closed.unwrap_or(*started + 10_000);
        }
        let path = self.state.join("owner.lock");
        fs::write(&path, text).expect("write the owner journal");
        set_modified(&path, modified);
    }

    fn log(&self, name: &str, text: &str, modified: u64) {
        let path = self.logs.join(name);
        fs::write(&path, text).expect("write a log");
        set_modified(&path, modified);
    }

    /// The observation of this state root. `status` reads F's log once more after it decides, so
    /// the fixture outlives every `status_of` of its observation.
    fn observed(&self) -> Observed {
        observe::observe_owner(
            &self.state,
            std::slice::from_ref(&self.logs),
            None,
            START_WINDOW_MS,
        )
        .unwrap_or_else(|failure| panic!("observe: {failure}"))
    }

    /// One owner, `epoch_closed`, closed at `T0 + 10_000`, whose log is `log`.
    fn closed_owner(log: &str) -> Self {
        let fixture = Self::new();
        fixture.journal(&[("epoch_closed", T0, Some(T0 + 10_000))]);
        fixture.log("actingd-1.log", log, T0 + 10_050);
        fixture
    }
}

fn set_modified(path: &Path, unix_ms: u64) {
    File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_millis(unix_ms)))
        .unwrap_or_else(|error| panic!("set the modification time of {}: {error}", path.display()));
}

fn record(observed: &Observed) -> Option<&OwnerRecord> {
    match &observed.journal {
        Journal::Record { record, .. } => Some(record),
        _ => None,
    }
}

/// What `status` reads of one observation: its decision, `last_shutdown` and the attention
/// outcomes that reading added.
fn status_of(observed: &Observed) -> (Decision, Option<Value>, Vec<Outcome>) {
    let decision = match decide::decide_observed(observed, &WatchdogState::default()) {
        Stage::Decided(decision) => decision,
        Stage::ConsiderStart => panic!("expected a decision before the start rows"),
    };
    let mut attention = Vec::new();
    let member = super::last_shutdown(
        &decision,
        record(observed),
        observed.terminal.as_ref(),
        &mut attention,
    );
    (decision, member, attention)
}

/// The decision as the report's `outcome` carries it.
fn envelope(decision: &Decision) -> Value {
    serde_json::to_value(decision.outcome().envelope(Detail::Full)).expect("the decision envelope")
}

/// The envelope of a formal close of `epoch`, as it is without the member.
fn formal_close(epoch: &str) -> Value {
    json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "watchdog_formal_close",
        "category": "info",
        "values": {"owner_epoch": epoch},
    })
}

fn members(member: &Value) -> BTreeSet<&str> {
    member
        .as_object()
        .expect("last_shutdown is an object")
        .keys()
        .map(String::as_str)
        .collect()
}

/// A formal close whose log holds the accepted line and then `runtime_stopped`: `last_shutdown`
/// names the line's time, id, source, actor, channel and via, each as the line has it, and the
/// closed record's `closed_at_unix_ms` as `completed_at_unix_ms`; a request that passed no door
/// has no `channel` and no `via`; a close record without `closed_at_unix_ms` gives no
/// `completed_at_unix_ms`. The decision is the formal close it is without the line.
#[test]
fn sd_watch_a_close_after_an_accepted_request_names_who_asked_and_when() {
    let line = accepted(
        EventSource::Lab,
        EventActor::Lab,
        Some((RuntimeChannel::Lab, Some(ChannelVia::Ui))),
    );
    let fixture = Fixture::closed_owner(&stopped_log(&line));
    let observed = fixture.observed();
    let (decision, member, attention) = status_of(&observed);
    assert_eq!(envelope(&decision), formal_close("epoch_closed"));
    assert!(attention.is_empty(), "{attention:?}");
    let member = member.expect("last_shutdown");
    assert_eq!(member["requested_at_unix_ms"], json!(ASKED_AT), "{member}");
    assert_eq!(member["request_id"], json!(REQUEST), "{member}");
    assert_eq!(member["source"], json!("lab"), "{member}");
    assert_eq!(member["actor"], json!("lab"), "{member}");
    assert_eq!(member["channel"], json!("lab"), "{member}");
    assert_eq!(member["via"], json!("ui"), "{member}");
    assert_eq!(
        member["completed_at_unix_ms"],
        json!(T0 + 10_000),
        "{member}"
    );
    assert_eq!(
        members(&member),
        BTreeSet::from([
            "actor",
            "channel",
            "completed_at_unix_ms",
            "request_id",
            "requested_at_unix_ms",
            "source",
            "via",
        ]),
        "{member}"
    );

    let no_door = accepted(EventSource::Cli, EventActor::Cli, None);
    let fixture = Fixture::closed_owner(&stopped_log(&no_door));
    let observed = fixture.observed();
    let (decision, member, attention) = status_of(&observed);
    assert_eq!(envelope(&decision), formal_close("epoch_closed"));
    assert!(attention.is_empty(), "{attention:?}");
    let member = member.expect("last_shutdown of a request that passed no door");
    assert_eq!(member["source"], json!("cli"), "{member}");
    assert_eq!(member["actor"], json!("cli"), "{member}");
    assert_eq!(
        members(&member),
        BTreeSet::from([
            "actor",
            "completed_at_unix_ms",
            "request_id",
            "requested_at_unix_ms",
            "source",
        ]),
        "{member}"
    );

    let unclosed = Fixture::new();
    unclosed.journal(&[("epoch_closed", T0, None)]);
    unclosed.log("actingd-1.log", &stopped_log(&line), T0 + 10_050);
    let (decision, member, attention) = status_of(&unclosed.observed());
    assert_eq!(envelope(&decision), formal_close("epoch_closed"));
    assert!(attention.is_empty(), "{attention:?}");
    let member = member.expect("last_shutdown of a close record without its time");
    assert_eq!(member["requested_at_unix_ms"], json!(ASKED_AT), "{member}");
    assert!(member.get("completed_at_unix_ms").is_none(), "{member}");
}

/// A formal close whose log has no accepted line (a Runtime from before the line), or holds
/// only one that is no envelope, has no `last_shutdown` and adds no attention; the decision is
/// the formal close.
#[test]
fn sd_watch_a_close_without_the_line_has_no_member() {
    let torn = "OUTCOME actingd: {\"schema_version\":\"actingcommand.outcome.v1\",\"code\":\"runtime_shutdown_accepted\",\"cat\n";
    for log in [stopped_log(""), stopped_log(torn)] {
        let fixture = Fixture::closed_owner(&log);
        let observed = fixture.observed();
        let (decision, member, attention) = status_of(&observed);
        assert_eq!(envelope(&decision), formal_close("epoch_closed"), "{log}");
        assert_eq!(member, None, "{log}");
        assert!(attention.is_empty(), "{log}: {attention:?}");
    }
}

/// An accepted line with a value missing or outside its words (source, actor, channel, via,
/// request id, time) gives no `last_shutdown` and exactly one attention outcome,
/// `watchdog_shutdown_line_unrecognised` (warning) with the log and the value's name; the
/// decision is the formal close.
#[test]
fn sd_watch_a_broken_line_has_no_member_and_one_warning() {
    let rows: [(&str, Option<Value>); 8] = [
        ("source", None),
        ("source", Some(json!("robot"))),
        ("actor", Some(json!(7))),
        ("channel", Some(json!("console"))),
        ("via", Some(json!("lab"))),
        ("request_id", Some(json!("request_42"))),
        ("at_unix_ms", None),
        ("at_unix_ms", Some(json!("soon"))),
    ];
    for (name, value) in rows {
        let mut values = accepted_values();
        match &value {
            Some(value) => values[name] = value.clone(),
            None => {
                values
                    .as_object_mut()
                    .expect("the values")
                    .remove(name)
                    .expect("a value of the whole line");
            }
        }
        let line = daemon_lines(
            "INFO",
            &info(HostCode::RuntimeShutdownAccepted.as_str(), values),
        );
        let fixture = Fixture::closed_owner(&stopped_log(&line));
        let observed = fixture.observed();
        let (decision, member, attention) = status_of(&observed);
        assert_eq!(envelope(&decision), formal_close("epoch_closed"), "{line}");
        assert_eq!(member, None, "{line}");
        let [warning] = attention.as_slice() else {
            panic!("one attention outcome for {name} {value:?}: {attention:?}");
        };
        let warning =
            serde_json::to_value(warning.envelope(Detail::Full)).expect("the warning envelope");
        let log = &observed.terminal.as_ref().expect("F's log").log;
        assert_eq!(
            warning,
            json!({
                "schema_version": "actingcommand.outcome.v1",
                "code": "watchdog_shutdown_line_unrecognised",
                "category": "warning",
                "values": {"log": log, "name": name},
            }),
            "{line}"
        );
    }
    assert_eq!(
        ActingctlCode::WatchdogShutdownLineUnrecognised.as_str(),
        "watchdog_shutdown_line_unrecognised"
    );
}

/// An earlier owner's log holds the accepted line and this owner's does not: no
/// `last_shutdown`, whether F found this owner's log or row 6′ looked back to the earlier one
/// because this owner left none. The decision is this owner's formal close.
#[test]
fn sd_watch_an_earlier_owners_line_is_not_this_close() {
    let line = accepted(
        EventSource::Lab,
        EventActor::Lab,
        Some((RuntimeChannel::Lab, Some(ChannelVia::Mcp))),
    );
    let owners = [
        ("epoch_one", T0, Some(T0 + 10_000)),
        ("epoch_two", T0 + 20_000, Some(T0 + 30_000)),
    ];

    let logged = Fixture::new();
    logged.journal(&owners);
    logged.log("actingd-1.log", &stopped_log(&line), T0 + 10_050);
    logged.log("actingd-2.log", &stopped_log(""), T0 + 30_050);
    let observed = logged.observed();
    assert!(
        observed
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.log.ends_with("actingd-2.log")),
        "F is this owner's log"
    );
    let (decision, member, attention) = status_of(&observed);
    assert_eq!(envelope(&decision), formal_close("epoch_two"));
    assert_eq!(member, None);
    assert!(attention.is_empty(), "{attention:?}");

    let unlogged = Fixture::new();
    unlogged.journal(&owners);
    unlogged.log("actingd-1.log", &stopped_log(&line), T0 + 10_050);
    let observed = unlogged.observed();
    assert!(observed.terminal.is_none(), "this owner left no log");
    assert!(
        observed
            .earlier_terminal
            .as_ref()
            .is_some_and(|terminal| terminal.log.ends_with("actingd-1.log")),
        "row 6′ read the earlier owner's log"
    );
    let (decision, member, attention) = status_of(&observed);
    assert_eq!(envelope(&decision), formal_close("epoch_two"));
    assert_eq!(member, None);
    assert!(attention.is_empty(), "{attention:?}");
}

/// A live Runtime has no `last_shutdown`, though the log the observation holds has the accepted
/// line: the same observation with its owner gone has it. The decision is `watchdog_alive`.
#[test]
fn sd_watch_a_live_runtime_has_no_member() {
    let line = accepted(
        EventSource::Ui,
        EventActor::User,
        Some((RuntimeChannel::Ui, None)),
    );
    let fixture = Fixture::closed_owner(&stopped_log(&line));
    let closed = fixture.observed();
    let (_, member, _) = status_of(&closed);
    assert!(member.is_some(), "the closed owner's line is read");

    let live = Observed {
        lock: OwnerLock::Locked,
        live: Some(Ok(LiveOwner {
            pid: 7,
            owner_epoch: "epoch_live".to_owned(),
            started_at_unix_ms: T0 + 20_000,
        })),
        ..closed
    };
    let (decision, member, attention) = status_of(&live);
    assert_eq!(
        envelope(&decision),
        json!({
            "schema_version": "actingcommand.outcome.v1",
            "code": "watchdog_alive",
            "category": "info",
            "values": {"owner_epoch": "epoch_live", "pid": 7},
        })
    );
    assert_eq!(member, None);
    assert!(attention.is_empty(), "{attention:?}");
}
