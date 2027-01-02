// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (Workflow #374): the overview reads the watchdog's block, whose query of the
//! scheduled task may take tens of seconds, after every read of the Runtime, so that it takes
//! nothing of the time those have. Over the scripted Runtime; the order is read from one list both
//! sides write, no clock is waited for.

use super::*;
use actingcommand_contract::{OwnerEpoch, RuntimeOperation, RuntimeRequest, RuntimeResult};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// What was read, in order.
type Order = Arc<Mutex<Vec<&'static str>>>;

fn note(order: &Order, what: &'static str) {
    order.lock().expect("the order").push(what);
}

/// The status of a Runtime without instances.
fn status(
    order: Order,
    owner_epoch: OwnerEpoch,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert!(
            matches!(request.operation(), RuntimeOperation::Status { .. }),
            "{:?}",
            request.operation()
        );
        note(&order, "status");
        let status =
            RuntimeControlPlaneStatus::new(owner_epoch, Vec::new()).expect("the scripted status");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// What the fact refresh waits for: nothing.
fn fact_refresh(order: Order) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert!(
            matches!(request.operation(), RuntimeOperation::FactRefreshStatus),
            "{:?}",
            request.operation()
        );
        note(&order, "fact_refresh");
        ScriptedAnswer::completed(
            request,
            RuntimeResult::FactRefreshStatus {
                status: Box::new(RuntimeFactRefreshStatus {
                    cycle_seq: 0,
                    transition_seq: 0,
                    instances: Vec::new(),
                }),
            },
        )
    }
}

#[test]
fn the_watchdogs_block_is_read_after_every_read_of_the_runtime() {
    let state = TempDir::new().expect("tempdir");
    let order = Order::default();
    let runtime = ScriptedRuntime::start(state.path(), |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(Arc::clone(&order), owner_epoch))
                .request(fact_refresh(Arc::clone(&order))),
        ]
    });
    let client = RuntimeClient::connect(crate::front::client_config(state.path()))
        .expect("connect to the scripted Runtime");
    let request = OverviewRequest {
        instance: None,
        sections: Sections::parse(["lab_tool", "watchdog", "fact_refresh"]).expect("the blocks"),
    };
    let place = Place {
        root: None,
        install_root: None,
        state_root: None,
    };
    let watchdog = || {
        note(&order, "watchdog");
        json!({"decision": "neutral"})
    };
    let read = |client: Result<&RuntimeClient, Value>| {
        // An hour, which nothing here comes near.
        let deadline = Instant::now() + Duration::from_secs(60 * 60);
        read_with(client, &request, &place, deadline, &watchdog)
            .unwrap_or_else(|failure| panic!("the overview: {}", failure.outcome()))
    };

    let answered = read(Ok(&client));
    assert_eq!(
        *order.lock().expect("the order"),
        ["status", "fact_refresh", "watchdog"]
    );
    // The block is there, whole, and in the place it always had.
    assert_eq!(answered.result["watchdog"], json!({"decision": "neutral"}));
    assert_eq!(
        answered.result.keys().collect::<Vec<_>>(),
        ["daemon", "lab_tool", "watchdog", "fact_refresh"]
    );
    assert!(answered.warnings.is_empty());

    // Without a Runtime it is answered all the same.
    let offline = read(Err(json!({"class": "neutral"})));
    assert_eq!(offline.result["watchdog"], json!({"decision": "neutral"}));

    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
}
