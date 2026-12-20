// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S0 (since 0.12.181; `runtime-client` 34; the coordinator's rulings
// of 12-20; contracts/live-view.md), through the Runtime's own entry on a real host with a fake
// device:
// - h1: on a connection bound to `ui` and on one bound to `lab`, each of the four requests of a
//   view (an open of a scaled and of an original edge, a renew, a close, a status of one view and
//   of the connection's views) is taken, no `channel_request_refused`, and Denied `not_implemented`
//   with the operation of its kind; the receipt names the connection's channel and carries no
//   result and no terminal, and no record names the request.
// - h2: an open past a bound of the contract (an edge, a rate or a lease), sent as a client that
//   skipped the request's own check would send it, is Denied `invalid_live_view_request` on both
//   connections and records nothing.
// No device is touched; nothing sleeps.

use super::*;
use actingcommand_contract::{LiveViewEdge, LiveViewRequest, RuntimeChannel};
use serde_json::{Value, json};

const ALIAS: &str = "node.a";

/// A request of `client`'s connection with the envelope `(actor, source)`.
fn request_as(
    client: &TestClient,
    actor: EventActor,
    source: EventSource,
    operation: RuntimeOperation,
) -> RuntimeRequest {
    RuntimeRequest::new(
        client.ids.mint_request_id().expect("request id"),
        client.ids.mint_correlation_id().expect("correlation id"),
        None,
        actor,
        source,
        1,
        operation,
    )
    .expect("runtime request")
}

/// A connection bound to `channel` by its `BindChannel`.
fn bound_client(host: &RuntimeHost, channel: RuntimeChannel) -> TestClient {
    let mut client = TestClient::connect(host);
    let bind = client.request(RuntimeOperation::BindChannel {
        channel,
        via: None,
        initiator: None,
    });
    let bound = client.send(&bind);
    assert_eq!(bound.state(), RuntimeReceiptState::Completed, "{channel:?}");
    client
}

/// How many records of the ledger name `request`.
fn records(host: &RuntimeHost, request: &RuntimeRequest) -> usize {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .into_iter()
        .filter(|event| event.links().request_id() == Some(&request.request_id()))
        .count()
}

/// A member of an open's request and how to put it past its bound in the request's JSON.
type PastBound = (&'static str, fn(&mut Value));

/// The two connections: `ui` with a client's envelope, whose receipts carry the full outcome, and
/// `lab` with the Lab's.
const CONNECTIONS: [(RuntimeChannel, EventActor, EventSource); 2] = [
    (RuntimeChannel::Ui, EventActor::Cli, EventSource::Cli),
    (RuntimeChannel::Lab, EventActor::Lab, EventSource::Lab),
];

#[test]
fn live_view_s0_h1_on_ui_and_lab_each_request_is_not_implemented_and_records_nothing() {
    let root = TempDir::new().expect("tempdir");
    let host = host_with_state(&root, ALIAS, Arc::new(FakeState::default()));
    for (channel, actor, source) in CONNECTIONS {
        let mut client = bound_client(&host, channel);
        for (operation, location) in [
            (
                RuntimeOperation::OpenLiveView {
                    instance_alias: ALIAS.to_owned(),
                    request: LiveViewRequest::default(),
                },
                "live_view_open",
            ),
            (
                RuntimeOperation::OpenLiveView {
                    instance_alias: ALIAS.to_owned(),
                    request: LiveViewRequest {
                        edge: LiveViewEdge::Original {},
                        max_fps: 1,
                        ttl_ms: 30_000,
                    },
                },
                "live_view_open",
            ),
            (
                RuntimeOperation::RenewLiveView { view_id: 1 },
                "live_view_renew",
            ),
            (
                RuntimeOperation::CloseLiveView { view_id: 1 },
                "live_view_close",
            ),
            (
                RuntimeOperation::LiveViewStatus { view_id: Some(1) },
                "live_view_status",
            ),
            (
                RuntimeOperation::LiveViewStatus { view_id: None },
                "live_view_status",
            ),
        ] {
            let request = request_as(&client, actor, source, operation);
            let receipt = client.send(&request);
            assert_eq!(
                (receipt.state(), receipt.outcome().code().as_str()),
                (RuntimeReceiptState::Denied, "not_implemented"),
                "{channel:?} {location}: {receipt:?}"
            );
            assert_eq!(
                receipt.outcome().value("operation"),
                Some(&json!(location)),
                "{channel:?}: {receipt:?}"
            );
            assert_eq!(receipt.channel(), Some(channel), "{location}");
            assert!(receipt.result().is_none(), "{receipt:?}");
            assert!(receipt.terminal().is_none(), "{receipt:?}");
            assert_eq!(records(&host, &request), 0, "{channel:?} {location}");
        }
    }
    host.close().expect("close host");
}

#[test]
fn live_view_s0_h2_an_open_past_a_bound_is_refused_and_records_nothing() {
    let root = TempDir::new().expect("tempdir");
    let host = host_with_state(&root, ALIAS, Arc::new(FakeState::default()));
    let past_bounds: [PastBound; 6] = [
        ("edge.max_edge", |request| {
            request["edge"]["max_edge"] = json!(319);
        }),
        ("edge.max_edge", |request| {
            request["edge"]["max_edge"] = json!(1281);
        }),
        ("max_fps", |request| request["max_fps"] = json!(0)),
        ("max_fps", |request| request["max_fps"] = json!(61)),
        ("ttl_ms", |request| request["ttl_ms"] = json!(1999)),
        ("ttl_ms", |request| request["ttl_ms"] = json!(30_001)),
    ];
    for (channel, actor, source) in CONNECTIONS {
        let mut client = bound_client(&host, channel);
        for (member, past) in past_bounds {
            let valid = request_as(
                &client,
                actor,
                source,
                RuntimeOperation::OpenLiveView {
                    instance_alias: ALIAS.to_owned(),
                    request: LiveViewRequest::default(),
                },
            );
            let mut wire = serde_json::to_value(valid).expect("request JSON");
            past(&mut wire["operation"]["request"]);
            let request =
                serde_json::from_value::<RuntimeRequest>(wire).expect("the frame decodes");
            assert!(request.validate().is_err(), "{member}");
            let receipt = client.send(&request);
            assert_eq!(
                (receipt.state(), receipt.outcome().code().as_str()),
                (RuntimeReceiptState::Denied, "invalid_live_view_request"),
                "{channel:?} {member}: {receipt:?}"
            );
            assert!(receipt.result().is_none(), "{receipt:?}");
            assert_eq!(records(&host, &request), 0, "{channel:?} {member}");
        }
    }
    host.close().expect("close host");
}
