// SPDX-License-Identifier: AGPL-3.0-only

// Who asked for an accepted shutdown (contracts/runtime-interface.md, "Who asked for an accepted
// shutdown"): a shutdown request the Runtime accepts is one report line `runtime_shutdown_accepted`
// (info), handed over after the request's `runtime.lifecycle_observed` record and before the stop
// is raised. `source` and `actor` are the request envelope's; `channel` and `via` the binding the
// door tagged the request with, no `channel` for a request that passed no door; `request_id` the
// request's and `at_unix_ms` the time of its record. A request whose record was not written makes
// no line; a refused request (busy, settling, another owner's target, a Runtime already stopping)
// makes none; `runtime_stopped` keeps its spelling and its values. One instance, a fake device and
// a manual Runtime clock; the settling case waits out the request's own settle, as `gate_503_sd1`
// does.

use super::gate_503_sd1::with_a_cycle_in_flight;
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ChannelBinding, ChannelVia, RuntimeChannel, RuntimeLifecyclePhase, RuntimePayload,
    RuntimeShutdownDecision, RuntimeShutdownTarget,
};
use serde_json::json;

const ALIAS: &str = "node.a";

/// A host of one instance on a manual Runtime clock.
fn start() -> (TempDir, RuntimeHost) {
    let root = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&root).with_runtime_clock(Arc::new(ManualRuntimeClock::new(1_000, 0))),
        Arc::new(FakeProvider::one(
            ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    (root, host)
}

/// A shutdown request of `target` on the `nth` asking connection, with the CLI's envelope, and
/// its receipt.
fn ask(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    target: RuntimeShutdownTarget,
    nth: u64,
) -> (RuntimeRequest, RuntimeReceipt) {
    let request = runtime_request(ids, RuntimeOperation::RequestShutdown { target });
    let connection = ConnectionId::new(900 + nth).expect("connection");
    let receipt = host
        .process_request_for_test(&request, connection)
        .expect("the shutdown receipt");
    (request, receipt)
}

/// Connection `connection` bound to `binding` by its `BindChannel`.
fn bind(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection: ConnectionId,
    binding: ChannelBinding,
) {
    let request = runtime_request(
        ids,
        RuntimeOperation::BindChannel {
            channel: binding.channel,
            via: binding.via,
            initiator: None,
        },
    );
    let answer = host
        .process_request_for_test(&request, connection)
        .expect("the binding's receipt");
    assert_eq!(
        answer.state(),
        RuntimeReceiptState::Completed,
        "{binding:?}: {answer:?}"
    );
}

/// The `runtime_shutdown_accepted` lines reported since the last take (the other report lines
/// are taken with them).
fn accepted_lines(host: &RuntimeHost) -> Vec<Outcome> {
    host.emulator_autostart_reports()
        .take()
        .expect("the report lines")
        .into_iter()
        .filter(|line| line.is(HostCode::RuntimeShutdownAccepted))
        .collect()
}

/// The records of `request`'s decision: the decision, the record's sequence and its time.
fn decisions_of(
    host: &RuntimeHost,
    request: &RuntimeRequest,
) -> Vec<(RuntimeShutdownDecision, u64, u64)> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("the records")
        .iter()
        .filter(|event| event.links().request_id() == Some(&request.request_id()))
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) => {
                match payload.phase() {
                    RuntimeLifecyclePhase::ShutdownRequest { decision, .. } => {
                        Some((decision, event.sequence(), event.timestamp_unix_ms()))
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// The request id as the line carries it.
fn request_id_value(request: &RuntimeRequest) -> serde_json::Value {
    serde_json::to_value(request.request_id()).expect("the request id")
}

// An accepted request on a connection bound to `lab` with `via` `ui`, sent with the Lab's
// envelope: exactly one line, after the request's record, naming the envelope's source and actor,
// the binding's channel and `via`, the request id and the record's time, and nothing else; the
// receipt's terminal is that record. A second request, refused as the Runtime already stops,
// adds no line.
#[test]
fn sd_line_an_accepted_request_is_one_line_naming_who_asked_and_when() {
    let (_root, host) = start();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let connection = ConnectionId::new(900).expect("connection");
    bind(
        &host,
        &ids,
        connection,
        ChannelBinding {
            channel: RuntimeChannel::Lab,
            via: Some(ChannelVia::Ui),
            initiator: None,
        },
    );
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        unix_ms_now().expect("wall clock"),
        RuntimeOperation::RequestShutdown {
            target: host.runtime_info().shutdown_target(),
        },
    )
    .expect("runtime request");
    let receipt = host
        .process_request_for_test(&request, connection)
        .expect("the shutdown receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Admitted,
        "{receipt:?}"
    );
    assert!(host.is_shutdown_requested().expect("stopping"));

    let decisions = decisions_of(&host, &request);
    let [(decision, sequence, at_unix_ms)] = decisions.as_slice() else {
        panic!("one record of the decision: {decisions:?}");
    };
    assert_eq!(*decision, RuntimeShutdownDecision::Accepted);
    assert_eq!(
        receipt.terminal().map(|terminal| terminal.sequence),
        Some(*sequence),
        "the receipt's terminal is the decision's record"
    );
    let lines = accepted_lines(&host);
    let [line] = lines.as_slice() else {
        panic!("exactly one line: {lines:?}");
    };
    assert_eq!(line.value("source"), Some(&json!("lab")), "{line}");
    assert_eq!(line.value("actor"), Some(&json!("lab")), "{line}");
    assert_eq!(line.value("channel"), Some(&json!("lab")), "{line}");
    assert_eq!(line.value("via"), Some(&json!("ui")), "{line}");
    assert_eq!(
        line.value("request_id"),
        Some(&request_id_value(&request)),
        "{line}"
    );
    assert_eq!(
        line.value("at_unix_ms"),
        Some(&json!(*at_unix_ms)),
        "the time of the decision's record: {line}"
    );
    let keys = line
        .values()
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        keys,
        BTreeSet::from([
            "actor",
            "at_unix_ms",
            "channel",
            "request_id",
            "source",
            "via"
        ]),
        "{line}"
    );

    let (again, refused) = ask(&host, &ids, host.runtime_info().shutdown_target(), 1);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        decisions_of(&host, &again)
            .iter()
            .map(|(decision, _, _)| *decision)
            .collect::<Vec<_>>(),
        [RuntimeShutdownDecision::AlreadyStopping]
    );
    assert!(
        accepted_lines(&host).is_empty(),
        "a Runtime already stopping adds no line"
    );
    host.close().expect("close the host");
}

// A request that passed no door (its channel `None`) is accepted with a line that names its
// envelope's source and actor, its id and its record's time, and no `channel` and no `via`.
#[test]
fn sd_line_a_request_that_passed_no_door_names_no_channel() {
    let (_root, host) = start();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &ids,
        RuntimeOperation::RequestShutdown {
            target: host.runtime_info().shutdown_target(),
        },
    );
    let receipt = host
        .process_request_without_channel_for_test(
            &request,
            ConnectionId::new(901).expect("connection"),
        )
        .expect("the shutdown receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Admitted,
        "{receipt:?}"
    );
    let decisions = decisions_of(&host, &request);
    let [(RuntimeShutdownDecision::Accepted, _, at_unix_ms)] = decisions.as_slice() else {
        panic!("one accepted record: {decisions:?}");
    };
    let lines = accepted_lines(&host);
    let [line] = lines.as_slice() else {
        panic!("exactly one line: {lines:?}");
    };
    assert_eq!(line.value("source"), Some(&json!("cli")), "{line}");
    assert_eq!(line.value("actor"), Some(&json!("cli")), "{line}");
    assert_eq!(line.value("channel"), None, "{line}");
    assert_eq!(line.value("via"), None, "{line}");
    assert_eq!(
        line.value("request_id"),
        Some(&request_id_value(&request)),
        "{line}"
    );
    assert_eq!(
        line.value("at_unix_ms"),
        Some(&json!(*at_unix_ms)),
        "{line}"
    );
    host.close().expect("close the host");
}

// The line comes only after its record: a request whose decision record the ledger did not write
// (`fail_next_record_write_for_test`, a writer's failure, which stops the Runtime) makes no line.
#[test]
fn sd_line_a_decision_whose_record_was_not_written_makes_no_line() {
    let (_root, host) = start();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    host.fail_next_record_write_for_test(EventType::RuntimeLifecycleObserved)
        .expect("fail the next runtime.lifecycle_observed write");
    let (request, receipt) = ask(&host, &ids, host.runtime_info().shutdown_target(), 1);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        decisions_of(&host, &request).is_empty(),
        "no record of the decision"
    );
    assert!(
        accepted_lines(&host).is_empty(),
        "no line without its record"
    );
    assert!(host.close().is_err(), "the Runtime stopped");
}

// Refused requests make no line, each recorded with its decision: another owner's target, the
// settling answer while a cycle stays in flight past the request's settle, and a held lease.
#[test]
fn sd_line_a_refused_request_makes_no_line() {
    let (_root, host) = start();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let live = host.runtime_info().shutdown_target();
    let other = RuntimeShutdownTarget {
        pid: live.pid.wrapping_add(1),
        ..live
    };
    let (mismatch, refused) = ask(&host, &ids, other, 1);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    let (settling, refused) = with_a_cycle_in_flight(&host, || ask(&host, &ids, live, 2));
    assert_eq!(
        refused.outcome().code().as_str(),
        HostCode::RuntimeShutdownSettling.as_str(),
        "{refused:?}"
    );
    let mut client = TestClient::connect(&host);
    let _lease = client.acquire(ALIAS);
    let (busy, refused) = ask(&host, &ids, live, 3);
    assert_eq!(
        refused.outcome().code().as_str(),
        HostCode::RuntimeShutdownDenied.as_str(),
        "{refused:?}"
    );
    let decided = [&mismatch, &settling, &busy]
        .into_iter()
        .flat_map(|request| decisions_of(&host, request))
        .map(|(decision, _, _)| decision)
        .collect::<Vec<_>>();
    assert_eq!(
        decided,
        [
            RuntimeShutdownDecision::OwnerMismatch,
            RuntimeShutdownDecision::Busy,
            RuntimeShutdownDecision::Busy
        ]
    );
    assert!(accepted_lines(&host).is_empty(), "no line");
    assert!(!host.is_shutdown_requested().expect("running"));
    host.close().expect("close the host");
}

// `runtime_stopped`, the line the watchdog, the installer and the Lab read as the terminal outcome
// of a requested stop, keeps its spelling, its owner, its category and its values (none); the new
// line is another code.
#[test]
fn sd_line_runtime_stopped_keeps_its_spelling_and_its_values() {
    let catalog = actingcommand_contract::outcome::catalog_json().expect("the embedded catalog");
    let stopped = &catalog["codes"]["runtime_stopped"];
    assert_eq!(stopped["owner"], "actingd", "{stopped}");
    assert_eq!(stopped["category"], "info", "{stopped}");
    assert_eq!(stopped["values"], json!({}), "{stopped}");
    assert_eq!(
        HostCode::RuntimeShutdownAccepted.as_str(),
        "runtime_shutdown_accepted"
    );
}
