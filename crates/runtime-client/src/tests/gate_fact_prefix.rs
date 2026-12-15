// SPDX-License-Identifier: AGPL-3.0-only

// FACT-PREFIX (`runtime-client` 27; contracts/runtime-fact-store.md, "Read operation"): the reads of
// the Runtime's own facts by key prefixes over `ScriptedRuntime`, with no sleep and no device.
// 1. `runtime_fact_snapshot_by_prefixes` sends `key_prefixes` as given and answers the records the
//    Runtime kept, of the Runtime's scope and of an instance's alike, with the settings' version and
//    `records_total` as the Runtime answered them.
// 2. An answer without `records_total` (a Runtime of 26 or lower passes over the member and answers
//    the whole store) and an answer holding a record no prefix starts are unexpected results.
// 3. `runtime_fact_snapshot_kept` for a Runtime whose manifest does not declare 27 sends the whole
//    read every revision answers, without the member, and keeps the prefixes itself, its
//    `records_total` the whole read's count and its settings' version the whole read's; that read's
//    own refusal past the frame is answered as it is, and nothing else is sent.

use crate::test_support::{ScriptedAnswer, ScriptedConnection, ScriptedRuntime};
use crate::{ClientCode, RuntimeClient, RuntimeClientConfig, RuntimeFactRead};
use actingcommand_contract::{
    EventActor, EventSource, FactValue, IdentifierIssuer, InstanceId, OriginModule,
    RUNTIME_FACT_SCHEMA_VERSION, RuntimeErrorCode, RuntimeErrorProjection, RuntimeFactRecord,
    RuntimeFactScope, RuntimeFactSnapshot, RuntimeOperation, RuntimeReceiptState, RuntimeRequest,
    RuntimeResult,
};
use actingcommand_runtime_host::HostCode;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

/// An IO budget no answered exchange of these tests comes near.
const IO: Duration = Duration::from_secs(10);
/// The prefixes the reads ask: a Runtime-scoped family's start and an instance-scoped whole key.
const PREFIXES: [&str; 2] = ["config.parameters.", "task.game"];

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

fn instance() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

fn record(scope: RuntimeFactScope, key: &str) -> RuntimeFactRecord {
    RuntimeFactRecord {
        scope,
        key: key.to_owned(),
        value: FactValue::Integer(1),
        observed_at_unix_ms: 1,
        source: OriginModule::Policy,
        ttl_ms: None,
    }
}

/// The store's three records: a Runtime-scoped one each prefix keeps or not, and an instance's.
fn store(instance: InstanceId) -> Vec<RuntimeFactRecord> {
    vec![
        record(RuntimeFactScope::Runtime, "config.parameters.scheduling"),
        record(RuntimeFactScope::Runtime, "host.other"),
        record(
            RuntimeFactScope::Instance {
                instance_id: instance,
            },
            "task.game",
        ),
    ]
}

fn snapshot(records: Vec<RuntimeFactRecord>) -> RuntimeFactSnapshot {
    RuntimeFactSnapshot {
        schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
        ledger_position: 9,
        taken_at_unix_ms: 1,
        snapshot_id: 9,
        part: 1,
        parts: 1,
        records,
    }
}

/// The store's records the prefixes keep: the first and the instance's.
fn kept(instance: InstanceId) -> Vec<RuntimeFactRecord> {
    let mut records = store(instance);
    records.remove(1);
    records
}

/// A completed fact read of `records` with the settings' version 4 and `records_total`.
fn answer(
    request: &RuntimeRequest,
    records: Vec<RuntimeFactRecord>,
    records_total: Option<u32>,
) -> ScriptedAnswer {
    ScriptedAnswer::completed(
        request,
        RuntimeResult::RuntimeFactSnapshot {
            snapshot: snapshot(records),
            config_version: Some(4),
            records_total,
        },
    )
}

/// The operations of every fact read the script received.
fn fact_reads(runtime: ScriptedRuntime) -> Vec<RuntimeOperation> {
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
    record
        .connections
        .iter()
        .flat_map(|connection| connection.requests.iter())
        .filter(|request| {
            matches!(
                request.operation(),
                RuntimeOperation::RuntimeFactSnapshot { .. }
            )
        })
        .map(|request| request.operation().clone())
        .collect()
}

#[test]
fn fact_prefix_k1_the_read_by_prefixes_sends_them_and_answers_the_records_of_both_scopes() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance();
    let runtime = ScriptedRuntime::start(root.path(), move |_| {
        vec![
            ScriptedConnection::new()
                .request(move |request| answer(request, kept(instance), Some(3))),
        ]
    });
    let client = connect(root.path());
    let read = client
        .runtime_fact_snapshot_by_prefixes(&PREFIXES)
        .expect("the read by prefixes");
    drop(client);
    assert_eq!(
        read,
        RuntimeFactRead {
            snapshot: snapshot(kept(instance)),
            config_version: Some(4),
            records_total: 3,
        }
    );
    assert!(
        fact_reads(runtime)
            == [RuntimeOperation::runtime_fact_snapshot_by_prefixes(
                &PREFIXES
            )],
        "the prefixes sent as given"
    );
}

#[test]
fn fact_prefix_k2_an_answer_without_its_total_or_with_a_record_no_prefix_starts_is_unexpected() {
    let instance = instance();
    for (records, records_total) in [
        // A Runtime of 26 or lower: the member passed over, the whole store answered.
        (store(instance), None),
        (store(instance), Some(3)),
    ] {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), move |_| {
            vec![
                ScriptedConnection::new()
                    .request(move |request| answer(request, records, records_total)),
            ]
        });
        let client = connect(root.path());
        let error = client
            .runtime_fact_snapshot_by_prefixes(&PREFIXES)
            .expect_err("an answer the prefixes did not keep");
        drop(client);
        assert_eq!(
            error.code().as_str(),
            ClientCode::RuntimeResultUnexpected.code().as_str(),
            "{error:?}"
        );
        runtime.finish();
    }
}

#[test]
fn fact_prefix_k3_a_runtime_below_27_is_read_whole_and_its_refusal_answered_as_it_is() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance();
    let runtime = ScriptedRuntime::start(root.path(), move |_| {
        vec![
            ScriptedConnection::new()
                .request(move |request| answer(request, store(instance), None)),
        ]
    });
    let client = connect(root.path());
    let read = client
        .runtime_fact_snapshot_kept(&PREFIXES, false)
        .expect("the whole read, kept here");
    drop(client);
    assert_eq!(
        read,
        RuntimeFactRead {
            snapshot: snapshot(kept(instance)),
            config_version: Some(4),
            records_total: 3,
        },
        "the whole read's records kept by the prefixes, its version and its count"
    );
    assert!(
        fact_reads(runtime) == [RuntimeOperation::runtime_fact_snapshot()],
        "the whole read alone, without the member"
    );

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            ScriptedAnswer::failed(
                request,
                RuntimeReceiptState::Denied,
                RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                    .receipt_outcome(
                        Some(HostCode::RuntimeFactSnapshotTooLargeForFrame.code()),
                        None,
                    ),
            )
        })]
    });
    let client = connect(root.path());
    let error = client
        .runtime_fact_snapshot_kept(&PREFIXES, false)
        .expect_err("the whole read's refusal");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeRequestRejected.code().as_str(),
        "{error:?}"
    );
    assert_eq!(
        error.outcome().code().as_str(),
        HostCode::RuntimeFactSnapshotTooLargeForFrame
            .code()
            .as_str(),
        "the refusal answered as it is"
    );
    assert!(
        fact_reads(runtime) == [RuntimeOperation::runtime_fact_snapshot()],
        "nothing sent after the refusal"
    );
}
