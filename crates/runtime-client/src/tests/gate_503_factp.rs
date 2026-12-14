// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #503 FACT-P (0.12.105; register §1.563; contracts/instance-fact-store.md, "The frame
// bound with long lists"; `runtime-client` 16): the instance fact read in pages over
// `ScriptedRuntime`, with no sleep and no device.
// 1. `instance_fact_snapshot_page` sends `page` (`{}` for the first page, `{after}` after it)
//    through `send_or_dropped` and answers the page's records, the view's count and the next
//    cursor as the Runtime answered them.
// 2. A Runtime that does not know the member ends the connection after the request frame: once
//    the same owner answers again, the call is `runtime_operation_unsupported` (study 3.6, as for
//    `GoalPageView`); an answer without its page is unexpected.
// 3. Fix round 1 (ruling 1): `instance_fact_snapshot_whole` sends the read without a page first,
//    and only after its own refusal past the frame reads every page from the first to the last,
//    each after the page before's next cursor with the same prefix, and answers the pages' records
//    in order with the last page's source and `records_total`, the view unchanged.
// 4. Fix round 1 (ruling 1): a Runtime that drops every request carrying the member still answers
//    the whole read that fits one frame, from that one read; after the read's refusal past the
//    frame, a page it drops answers that refusal, with the settled drop as its related failure,
//    never `runtime_operation_unsupported` on top.

use crate::test_support::{ScriptedAnswer, ScriptedConnection, ScriptedRuntime};
use crate::{
    ClientCode, ClientLocation, RuntimeClient, RuntimeClientConfig, RuntimeClientErrorClass,
};
use actingcommand_contract::{
    EventActor, EventSource, FactContent, FactRecord, FactScope, FactTtlPolicy, FactTtlSource,
    FactValue, InstanceFactCursor, InstanceFactPageAnswer, InstanceFactView, RuntimeErrorCode,
    RuntimeErrorProjection, RuntimeOperation, RuntimeOperationKind, RuntimeReceiptState,
    RuntimeRequest, RuntimeResult, RuntimeStateSource,
};
use actingcommand_runtime_host::HostCode;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

/// An IO budget no answered exchange of these tests comes near.
const IO: Duration = Duration::from_secs(10);
const INSTANCE: &str = "node-01";

fn connect(state_root: &Path) -> RuntimeClient {
    RuntimeClient::connect(
        RuntimeClientConfig::new(
            state_root,
            crate::RuntimeChannel::Cli,
            EventActor::Cli,
            EventSource::Cli,
        )
        .with_io_timeout(IO),
    )
    .expect("runtime client")
}

/// One record of `INSTANCE` under `key`, valid for a day from the detector contract.
fn record(key: &str) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: INSTANCE.to_owned(),
        },
        key: key.to_owned(),
        content: FactContent::Inline {
            value: FactValue::Integer(1),
        },
        observed_at_unix_ms: 1_000,
        expires_at_unix_ms: Some(1_000 + 86_400_000),
        ttl_policy: Some(FactTtlPolicy {
            minimum_ms: 86_400_000,
            maximum_ms: 86_400_000,
            source: FactTtlSource::DetectorContract,
        }),
        confidence_milli: 990,
        source_detector: "detector.fixture".to_owned(),
        source_snapshot_id: format!("snapshot:factp-{key}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

fn cursor(key: &str) -> InstanceFactCursor {
    InstanceFactCursor::of(&record(key))
}

/// The source of a read sampled at `read_at`.
fn source(read_at: u64) -> RuntimeStateSource {
    RuntimeStateSource {
        instance_facts: None,
        runtime_facts: None,
        ledger_committed_head: 1,
        sampled_started_at_unix_ms: read_at,
        sampled_completed_at_unix_ms: read_at,
    }
}

/// A page of `INSTANCE` holding the records of `keys`, read at `read_at`, with `records_total`,
/// the view's count and, when `more`, the next page's cursor (its last record).
fn page(
    keys: &[&str],
    read_at: u64,
    records_total: Option<u32>,
    view_records: u32,
    more: bool,
) -> RuntimeResult {
    let records = keys.iter().copied().map(record).collect::<Vec<_>>();
    let next = records.last().filter(|_| more).map(InstanceFactCursor::of);
    RuntimeResult::InstanceFactSnapshot {
        snapshot: Box::new(InstanceFactView {
            instance_alias: INSTANCE.to_owned(),
            server_id: None,
            game_id: None,
            records,
        }),
        source: source(read_at),
        records_total,
        page: Some(Box::new(InstanceFactPageAnswer { view_records, next })),
    }
}

/// The read's own refusal past the frame (`instance_fact_snapshot_too_large_for_frame`, Denied), as
/// the Runtime answers a read without a page whose view does not fit one frame.
fn too_large(request: &RuntimeRequest) -> ScriptedAnswer {
    let RuntimeOperation::InstanceFactSnapshot { page: None, .. } = request.operation() else {
        panic!("the read without a page, not {:?}", request.operation());
    };
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false).receipt_outcome(
            Some(HostCode::InstanceFactSnapshotTooLargeForFrame.code()),
            None,
        ),
    )
}

/// A view of two records that fits one frame, as the Runtime answers the read without a page.
fn fits(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::completed(
        request,
        RuntimeResult::InstanceFactSnapshot {
            snapshot: Box::new(InstanceFactView {
                instance_alias: INSTANCE.to_owned(),
                server_id: None,
                game_id: None,
                records: vec![record("inventory.factp_a"), record("inventory.factp_b")],
            }),
            source: source(1_000),
            records_total: None,
            page: None,
        },
    )
}

/// `answer`, by a Runtime before FACT-P: a request that carries the member `page` is dropped (the
/// connection closed without a receipt), as such a Runtime's decoder drops it.
fn older(
    answer: fn(&RuntimeRequest) -> ScriptedAnswer,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| match request.operation() {
        RuntimeOperation::InstanceFactSnapshot { page: Some(_), .. } => ScriptedAnswer::Close,
        _ => answer(request),
    }
}

/// The instance fact reads `requests` holds, as their operations go on the wire.
fn fact_reads(requests: &[RuntimeRequest]) -> Vec<Value> {
    requests
        .iter()
        .filter(|request| request.operation().kind() == RuntimeOperationKind::InstanceFactSnapshot)
        .map(|request| serde_json::to_value(request.operation()).expect("encode the operation"))
        .collect()
}

// 1: the first page asks `page: {}`, the next `page: {after}` with the first page's next cursor;
// each answers the page as the Runtime answered it.
#[test]
fn factp_c1_a_page_is_asked_with_its_member_and_answered_as_the_runtime_answers_it() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new()
                .request(|request| {
                    ScriptedAnswer::completed(
                        request,
                        page(&["inventory.factp_a"], 1_000, None, 3, true),
                    )
                })
                .request(|request| {
                    ScriptedAnswer::completed(
                        request,
                        page(
                            &["inventory.factp_b", "inventory.factp_c"],
                            1_001,
                            None,
                            3,
                            false,
                        ),
                    )
                }),
        ]
    });
    let client = connect(root.path());
    let first = client
        .instance_fact_snapshot_page(INSTANCE, None, None)
        .expect("the first page");
    assert_eq!(
        (
            first.read.snapshot.records.clone(),
            first.read.records_total,
            first.view_records,
            first.next.clone(),
        ),
        (
            vec![record("inventory.factp_a")],
            None,
            3,
            Some(cursor("inventory.factp_a")),
        )
    );
    let second = client
        .instance_fact_snapshot_page(INSTANCE, None, first.next.clone())
        .expect("the next page");
    assert_eq!(
        (
            second.read.snapshot.records,
            second.read.source,
            second.view_records,
            second.next,
        ),
        (
            vec![record("inventory.factp_b"), record("inventory.factp_c")],
            source(1_001),
            3,
            None,
        )
    );
    drop(client);
    let received = runtime.finish();
    assert!(received.unscripted.is_empty(), "{:?}", received.unscripted);
    assert_eq!(
        fact_reads(&received.connections[0].requests),
        vec![
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE, "page": {}}),
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE,
                   "page": {"after": {"key": "inventory.factp_a",
                                      "scope": {"kind": "instance", "instance_id": INSTANCE}}}}),
        ]
    );
}

// 2: a Runtime before FACT-P cannot decode the member and ends the connection after the request
// frame; the reconnect's handshake answers the same owner epoch, so the call is
// `runtime_operation_unsupported`, settled. An answer that carries no page is unexpected.
#[test]
fn factp_c2_an_older_runtime_is_unsupported_and_an_answer_without_its_page_unexpected() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new().request(|_| ScriptedAnswer::Close),
            ScriptedConnection::new(),
        ]
    });
    let client = connect(root.path());
    let error = client
        .instance_fact_snapshot_page(INSTANCE, None, None)
        .expect_err("an older Runtime");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeOperationUnsupported.code().as_str(),
        "{error:?}"
    );
    assert_eq!(
        error.operation().as_str(),
        ClientLocation::RuntimeInstanceFactSnapshot
            .location()
            .as_str()
    );
    assert_ne!(error.disposition(), RuntimeClientErrorClass::Uncertain);
    let received = runtime.finish();
    assert!(received.unscripted.is_empty(), "{:?}", received.unscripted);

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            let RuntimeOperation::InstanceFactSnapshot { .. } = request.operation() else {
                panic!("an instance fact read, not {:?}", request.operation());
            };
            ScriptedAnswer::completed(
                request,
                RuntimeResult::InstanceFactSnapshot {
                    snapshot: Box::new(InstanceFactView {
                        instance_alias: INSTANCE.to_owned(),
                        server_id: None,
                        game_id: None,
                        records: vec![record("inventory.factp_a")],
                    }),
                    source: source(1_000),
                    records_total: None,
                    page: None,
                },
            )
        })]
    });
    let client = connect(root.path());
    let error = client
        .instance_fact_snapshot_page(INSTANCE, None, None)
        .expect_err("no page");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeResultUnexpected.code().as_str(),
        "{error:?}"
    );
    runtime.finish();
}

// 3 (fix round 1, ruling 1): the whole read sends the read without a page first; refused past the
// frame, it reads the first page, then the next after its cursor with the same prefix, until a
// page names no next one, and answers the pages' records in order, the last page's source and
// `records_total`; the pages agree on the view, so it did not change.
#[test]
fn factp_c3_the_whole_read_reads_every_page_in_order() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new()
                .request(too_large)
                .request(|request| {
                    ScriptedAnswer::completed(
                        request,
                        page(
                            &["inventory.factp_a", "inventory.factp_b"],
                            1_000,
                            Some(5),
                            3,
                            true,
                        ),
                    )
                })
                .request(|request| {
                    ScriptedAnswer::completed(
                        request,
                        page(&["inventory.factp_c"], 1_002, Some(5), 3, false),
                    )
                }),
        ]
    });
    let client = connect(root.path());
    let whole = client
        .instance_fact_snapshot_whole(INSTANCE, Some("inventory."))
        .expect("the whole read");
    drop(client);
    assert_eq!(
        whole.read.snapshot.records,
        vec![
            record("inventory.factp_a"),
            record("inventory.factp_b"),
            record("inventory.factp_c"),
        ]
    );
    assert_eq!(
        (
            whole.read.source,
            whole.read.records_total,
            whole.view_changed
        ),
        (source(1_002), Some(5), false)
    );
    let received = runtime.finish();
    assert!(received.unscripted.is_empty(), "{:?}", received.unscripted);
    assert_eq!(
        fact_reads(&received.connections[0].requests),
        vec![
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE,
                   "key_prefix": "inventory."}),
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE,
                   "key_prefix": "inventory.", "page": {}}),
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE,
                   "key_prefix": "inventory.",
                   "page": {"after": {"key": "inventory.factp_b",
                                      "scope": {"kind": "instance", "instance_id": INSTANCE}}}}),
        ]
    );
}

// 4 (fix round 1, ruling 1): a Runtime that cannot decode the member drops every request that
// carries it. The whole read that fits one frame is answered from the read without a page alone,
// one instant's view, and no page is asked. After the read's own refusal past the frame, the page
// it drops answers that refusal on top, the drop settled as `runtime_operation_unsupported` (the
// same owner answers the reconnect) as its related failure, and not uncertain.
#[test]
fn factp_c4_a_runtime_that_drops_the_member_still_answers_the_whole_read() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(older(fits))]
    });
    let client = connect(root.path());
    let whole = client
        .instance_fact_snapshot_whole(INSTANCE, None)
        .expect("the whole read in one frame");
    drop(client);
    assert_eq!(
        (whole.read.snapshot.records, whole.view_changed),
        (
            vec![record("inventory.factp_a"), record("inventory.factp_b")],
            false
        )
    );
    let received = runtime.finish();
    assert!(received.unscripted.is_empty(), "{:?}", received.unscripted);
    assert_eq!(
        fact_reads(&received.connections[0].requests),
        vec![json!({"operation": "instance_fact_snapshot", "instance": INSTANCE})]
    );

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new()
                .request(older(too_large))
                .request(older(too_large)),
            ScriptedConnection::new(),
        ]
    });
    let client = connect(root.path());
    let error = client
        .instance_fact_snapshot_whole(INSTANCE, None)
        .expect_err("the read's own refusal");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeRequestRejected.code().as_str(),
        "{error:?}"
    );
    let outcome = error.outcome();
    assert_eq!(
        outcome.code().as_str(),
        HostCode::InstanceFactSnapshotTooLargeForFrame
            .code()
            .as_str(),
        "{outcome:?}"
    );
    assert_eq!(
        outcome
            .causes()
            .iter()
            .map(|link| link.outcome().code().as_str())
            .collect::<Vec<_>>(),
        vec![ClientCode::RuntimeOperationUnsupported.code().as_str()],
        "{outcome:?}"
    );
    assert_ne!(error.disposition(), RuntimeClientErrorClass::Uncertain);
    let received = runtime.finish();
    assert!(received.unscripted.is_empty(), "{:?}", received.unscripted);
    assert_eq!(
        fact_reads(&received.connections[0].requests),
        vec![
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE}),
            json!({"operation": "instance_fact_snapshot", "instance": INSTANCE, "page": {}}),
        ]
    );
}
