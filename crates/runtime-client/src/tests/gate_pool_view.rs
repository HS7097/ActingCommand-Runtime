// SPDX-License-Identifier: AGPL-3.0-only

// POOL-VIEW (`runtime-client` 23; contracts/runtime-interface.md, "The pools of an application";
// the coordinator's test T4): `pool_view` over `ScriptedRuntime`, with no sleep and no device.
// 1. It sends `PoolView` with its one member as given through `send_or_dropped`, and answers the
//    view the Runtime answered, row by row.
// 2. A Runtime that does not know the kind (revision 22 or lower) ends the connection after the
//    request frame: once the same owner answers again, the call is `runtime_operation_unsupported`,
//    settled; a view that names another instance is unexpected.
// Workflow #522 BOOK-B5-1 (`runtime-client` 39; the coordinator's rulings of 12-26 on B5):
// 3. `pool_view_with_book` asks for the resource book and answers what the Runtime says of it; an
//    older Runtime is unsupported, and an answer that does not say what was asked unexpected.
// The pools, keys and numbers are made up.

use crate::test_support::{ScriptedAnswer, ScriptedConnection, ScriptedRuntime};
use crate::{
    ClientCode, ClientLocation, RuntimeClient, RuntimeClientConfig, RuntimeClientErrorClass,
};
use actingcommand_contract::outcome::{Detail, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    EventActor, EventSource, GoalPageText, PoolBookState, PoolBookStop, PoolCapacitySource,
    PoolReadingPending, PoolReadingSource, PoolView, PoolViewBook, PoolViewCapacity,
    PoolViewRegeneration, PoolViewRow, RUNTIME_RECEIPT_SCHEMA_VERSION, RuntimeOperation,
    RuntimeOperationKind, RuntimeReceipt, RuntimeRequest, RuntimeResult,
};
use serde_json::json;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

/// An IO budget no answered exchange of these tests comes near.
const IO: Duration = Duration::from_secs(10);
const INSTANCE: &str = "node-01";
const OTHER_INSTANCE: &str = "node-02";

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

/// A completed receipt of `request` carrying `result`, its outcome the kind's success code.
fn completed(request: &RuntimeRequest, result: RuntimeResult) -> ScriptedAnswer {
    let code = request
        .operation()
        .kind()
        .success_code()
        .expect("PoolView completes with its own code");
    let receipt = json!({
        "schema_version": RUNTIME_RECEIPT_SCHEMA_VERSION,
        "request_id": request.request_id(),
        "correlation_id": request.correlation_id(),
        "state": "completed",
        "result": result,
        "outcome": OutcomeEnvelope::new(&Outcome::new(code), Detail::Full),
    });
    let receipt: RuntimeReceipt =
        serde_json::from_value(receipt).expect("a completed scripted receipt");
    receipt.validate().expect("the completed receipt validates");
    ScriptedAnswer::Receipt(Box::new(receipt))
}

/// `instance_alias`'s view: a pool read from its fact whose capacity a fact gives and that
/// regenerates, named by its valuation and by a tables item; a pool observed through an outcome;
/// two rows of three in all.
fn view(instance_alias: &str) -> PoolView {
    PoolView {
        instance_alias: instance_alias.to_owned(),
        read_at_unix_ms: 1_000_000,
        as_of_ledger_position: 42,
        catalog_hash: Some(format!("sha256:{}", "c".repeat(64))),
        pools: vec![
            PoolViewRow {
                pool: "pool.regen".to_owned(),
                source: PoolReadingSource::Fact,
                fact_key: Some("resource.regen".to_owned()),
                current: Some(6),
                observed_at_unix_ms: Some(990_000),
                fresh_until_unix_ms: Some(1_090_000),
                pending: None,
                capacity: PoolViewCapacity {
                    source: PoolCapacitySource::Fact,
                    fact_key: Some("resource.regen_cap".to_owned()),
                    value: Some(8),
                    pending: None,
                },
                regenerating: Some(PoolViewRegeneration {
                    amount: 1,
                    per_ms: 10_000,
                }),
                valuation_name: Some("Regen".to_owned()),
                valuation_unit: Some("pt".to_owned()),
                names: Some(GoalPageText(vec![
                    ("en".to_owned(), "Energy".to_owned()),
                    ("fr".to_owned(), "Energie".to_owned()),
                ])),
                book: None,
            },
            PoolViewRow {
                pool: "pool.outcome".to_owned(),
                source: PoolReadingSource::Outcome,
                fact_key: None,
                current: None,
                observed_at_unix_ms: None,
                fresh_until_unix_ms: None,
                pending: Some(PoolReadingPending::NotObservable),
                capacity: PoolViewCapacity {
                    source: PoolCapacitySource::Constant,
                    fact_key: None,
                    value: Some(100),
                    pending: None,
                },
                regenerating: None,
                valuation_name: None,
                valuation_unit: None,
                names: None,
                book: None,
            },
        ],
        pools_total: 3,
        book_in_use: None,
    }
}

/// [`view`] of the instance as a Runtime answers it to one that asked for the book: books in use, the
/// first pool's key stopped by a start.
fn view_with_book() -> PoolView {
    let mut view = view(INSTANCE);
    view.book_in_use = Some(true);
    view.pools[0].book = Some(PoolViewBook {
        state: PoolBookState::Stopped,
        current: None,
        unconfirmed_gain: false,
        base_observed_at_unix_ms: Some(980_000),
        as_of_unix_ms: 995_000,
        runs: Some(2),
        stopped_by: Some(PoolBookStop::Restart),
    });
    view
}

/// What the scripted Runtime's one connection was sent of `PoolView`, as JSON, and nothing beyond the
/// script.
fn sent(runtime: ScriptedRuntime) -> Vec<serde_json::Value> {
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
    record.connections[0]
        .requests
        .iter()
        .filter(|request| request.operation().kind() == RuntimeOperationKind::PoolView)
        .map(|request| serde_json::to_value(request.operation()).expect("encode the operation"))
        .collect()
}

// 1: the request as given and the view as answered. The call sends `PoolView` with its alias and
// nothing else, and answers the scripted view whole, every row and member as it came.
#[test]
fn pool_view_t4_c1_pool_view_sends_its_member_as_given_and_answers_the_view() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            completed(
                request,
                RuntimeResult::PoolViewed {
                    view: Box::new(view(INSTANCE)),
                },
            )
        })]
    });
    let client = connect(root.path());
    let answered = client.pool_view(INSTANCE).expect("the view");
    assert_eq!(answered, view(INSTANCE));
    drop(client);
    assert_eq!(
        sent(runtime),
        vec![json!({"operation": "pool_view", "instance_alias": INSTANCE})]
    );
}

// 3: the call sends `PoolView` with `with_book` and answers the scripted view whole, `book_in_use` and
// the pool's book in it. A Runtime of revision 38 does not decode the member and ends the connection:
// `runtime_operation_unsupported`, settled. An answer that says nothing of the book it was asked for is
// unexpected, and so is one that says it to a call that did not ask.
#[test]
fn pool_view_b3_the_book_is_asked_for_and_an_older_runtime_is_unsupported() {
    let answering = |root: &TempDir, view: PoolView| {
        ScriptedRuntime::start(root.path(), move |_| {
            vec![ScriptedConnection::new().request(move |request| {
                completed(
                    request,
                    RuntimeResult::PoolViewed {
                        view: Box::new(view),
                    },
                )
            })]
        })
    };
    let root = TempDir::new().expect("tempdir");
    let runtime = answering(&root, view_with_book());
    let client = connect(root.path());
    let answered = client.pool_view_with_book(INSTANCE).expect("the view");
    assert_eq!(answered, view_with_book());
    drop(client);
    assert_eq!(
        sent(runtime),
        vec![json!({"operation": "pool_view", "instance_alias": INSTANCE, "with_book": true})]
    );

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new().request(|_| ScriptedAnswer::Close),
            ScriptedConnection::new(),
        ]
    });
    let client = connect(root.path());
    let error = client
        .pool_view_with_book(INSTANCE)
        .expect_err("an older Runtime");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeOperationUnsupported.code().as_str(),
        "{error:?}"
    );
    assert_ne!(error.disposition(), RuntimeClientErrorClass::Uncertain);
    assert_eq!(sent(runtime).len(), 1);

    for (asks, view) in [(true, view(INSTANCE)), (false, view_with_book())] {
        let root = TempDir::new().expect("tempdir");
        let runtime = answering(&root, view);
        let client = connect(root.path());
        let error = if asks {
            client.pool_view_with_book(INSTANCE)
        } else {
            client.pool_view(INSTANCE)
        }
        .expect_err("an answer to another question");
        drop(client);
        assert_eq!(
            error.code().as_str(),
            ClientCode::RuntimeResultUnexpected.code().as_str(),
            "asks: {asks}: {error:?}"
        );
        runtime.finish();
    }
}

// 2: a Runtime that does not know the kind (revision 22 or lower) ends the connection after the
// request frame; the reconnect's handshake answers the same owner epoch, so the call is
// `runtime_operation_unsupported`, settled (the request was not performed). A view that names
// another instance is unexpected.
#[test]
fn pool_view_t4_c2_an_older_runtime_is_unsupported_and_another_instances_view_unexpected() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new().request(|_| ScriptedAnswer::Close),
            ScriptedConnection::new(),
        ]
    });
    let client = connect(root.path());
    let error = client.pool_view(INSTANCE).expect_err("an older Runtime");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeOperationUnsupported.code().as_str(),
        "{error:?}"
    );
    assert_eq!(
        error.operation().as_str(),
        ClientLocation::RuntimePoolView.location().as_str()
    );
    assert_ne!(error.disposition(), RuntimeClientErrorClass::Uncertain);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            let RuntimeOperation::PoolView { .. } = request.operation() else {
                panic!("a pool view, not {:?}", request.operation());
            };
            completed(
                request,
                RuntimeResult::PoolViewed {
                    view: Box::new(view(OTHER_INSTANCE)),
                },
            )
        })]
    });
    let client = connect(root.path());
    let error = client
        .pool_view(INSTANCE)
        .expect_err("another instance's view");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeResultUnexpected.code().as_str(),
        "{error:?}"
    );
    assert_eq!(
        error.operation().as_str(),
        ClientLocation::RuntimePoolView.location().as_str()
    );
    runtime.finish();
}
