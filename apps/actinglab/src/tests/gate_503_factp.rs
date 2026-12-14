// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #503 FACT-P (0.12.105; register §1.563; contracts/instance-fact-store.md, "The frame
// bound with long lists"; contracts/lab-operations.json, the rows facts, remedy and remedy lift):
// the Lab's reads of an instance whose facts pass one frame, against a Runtime host started here
// with its frame lowered by the seam `with_maximum_frame_bytes` and the authoring tests' fake
// instance (no device, no policy section, so its facts are its own). No clock is read here: the
// padding is observed at the time `remedy set` wrote its record and never expires (fix round 1,
// ruling 6: nothing of the test depends on how long the runner takes).
// - The instance's read without a page is refused (`instance_fact_snapshot_too_large_for_frame`).
// - The Lab's `facts` of the instance reads every page and answers the whole view as before:
//   every record once, in the view's order, the records the host's store holds, and
//   `records_total` and `records_kept` their count; the view did not change, so no warning.
// - `remedy get` and `remedy lift` ask the remedy key's records alone and answer: `get` the record
//   `remedy set` wrote, in effect; `lift` a new observation naming the record it replaced.
// Fix round 1 (rulings 1 and 4), l2, over a scripted Runtime: the read without a page refused past
// the frame, the Lab's `facts` reads the pages; a record enters behind the cursor between the two
// pages (the second page counts one more record in the view): the answer holds every record the
// pages answered, once and in order, not the one that entered, and one warning,
// `instance_facts_view_changed`.

use super::gate_463_s17::{INSTANCE, instance, status};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    EventActor, EventSource, FactContent, FactRecord, FactScalar, FactScope, FactValue,
    IdentifierIssuer, InstanceFactContext, InstanceFactCursor, InstanceFactPage,
    InstanceFactPageAnswer, InstanceFactView, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeOperation, RuntimeReceiptState, RuntimeRequest, RuntimeResult, RuntimeStateSource,
};
use actingcommand_lab_ops::{facts, remedy};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_host::{RuntimeHost, RuntimeHostConfig};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

/// The fake instance of `super::AuthoringRuntimeProvider`.
const ALIAS: &str = "fixture-game-a";
/// The host's frame: it holds the instance's few records and the Lab's requests, not the padding.
const FRAME_BYTES: usize = 16_384;
/// The padding: records of a 900-byte string each, more than one frame together.
const PADDING: usize = 24;

fn framed_host(state_root: &Path) -> RuntimeHost {
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    RuntimeHost::start(
        RuntimeHostConfig::new(state_root, b"actinglab-factp-test")
            .with_maximum_frame_bytes(FRAME_BYTES),
        Arc::new(super::AuthoringRuntimeProvider { instance_id }),
    )
    .expect("Runtime host")
}

fn connect(state_root: &Path) -> RuntimeClient {
    RuntimeClient::connect(RuntimeClientConfig::new(
        state_root,
        RuntimeChannel::Cli,
        EventActor::Cli,
        EventSource::Cli,
    ))
    .expect("runtime client")
}

/// A padding record of the instance, observed at `observed_at_unix_ms`, with no expiry (fix round
/// 1, ruling 6: it cannot expire while the test runs, however slow the runner).
fn padding(index: usize, observed_at_unix_ms: u64) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: ALIAS.to_owned(),
        },
        key: format!("inventory.factp_pad_{index:02}"),
        content: FactContent::Inline {
            value: FactValue::String("x".repeat(900)),
        },
        observed_at_unix_ms,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 900,
        source_detector: "detector.fixture".to_owned(),
        source_snapshot_id: format!("snapshot:factp-pad-{index}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

/// An answer of `remedy`, or the outcome it failed with.
fn remedy_answer(answered: Result<Value, remedy::Failure>, what: &str) -> Value {
    answered.unwrap_or_else(|failure| panic!("{what}: {}", failure.outcome()))
}

#[test]
fn factp_l1_facts_reads_every_page_and_the_remedy_reads_ask_their_key_alone() {
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(root.path());
    let client = connect(root.path());
    let rows = vec![BTreeMap::from([
        ("row".to_owned(), FactScalar::String("none".to_owned())),
        ("need".to_owned(), FactScalar::String("need_a".to_owned())),
    ])];
    let set = remedy_answer(
        remedy::set(
            &client,
            &remedy::Target::Instance(ALIAS.to_owned()),
            rows,
            remedy::MCP_DETECTOR,
        ),
        "remedy set",
    );
    let observed_at_unix_ms = set["observed_at_unix_ms"]
        .as_u64()
        .expect("the record's time");
    for index in 0..PADDING {
        host.publish_fact(padding(index, observed_at_unix_ms))
            .expect("a padding record");
    }

    let refused = client
        .instance_fact_snapshot(ALIAS)
        .expect_err("the whole view passes the frame");
    assert_eq!(
        refused.outcome().code().as_str(),
        "instance_fact_snapshot_too_large_for_frame"
    );

    let view = host
        .instance_fact_snapshot(InstanceFactContext {
            instance_id: ALIAS.to_owned(),
            server_id: "fixture-server".to_owned(),
            game_id: "fixture-game".to_owned(),
        })
        .expect("the host's view")
        .records;
    assert!(view.len() > PADDING, "{}", view.len());
    let answered = facts::read(
        &client,
        &facts::FactsRequest::Instance {
            selector: ALIAS.to_owned(),
            key_prefix: None,
        },
    )
    .expect("the Lab's facts of the instance");
    assert!(answered.warnings.is_empty(), "{:?}", answered.warnings);
    let answer = answered.answer;
    assert_eq!(answer["scope"], json!("instance"));
    assert_eq!(
        answer["snapshot"]["records"],
        serde_json::to_value(&view).expect("the view as JSON"),
        "every record once, in the view's order"
    );
    assert_eq!(answer["records_total"], json!(view.len()));
    assert_eq!(answer["records_kept"], json!(view.len()));

    let got = remedy_answer(remedy::get(&client, ALIAS), "remedy get");
    let listed = got["records"].as_array().cloned().unwrap_or_default();
    assert_eq!(listed.len(), 1, "{got}");
    assert_eq!(
        (
            &listed[0]["source_snapshot_id"],
            &listed[0]["in_effect"],
            &got["in_effect"],
        ),
        (&set["source_snapshot_id"], &json!(true), &set["scope"]),
        "{got}"
    );
    let lifted = remedy_answer(
        remedy::lift(&client, ALIAS, remedy::MCP_DETECTOR),
        "remedy lift",
    );
    assert_eq!(
        (
            &lifted["previous_source_snapshot_id"],
            &lifted["rows_total"]
        ),
        (&set["source_snapshot_id"], &json!(1)),
        "{lifted}"
    );
    assert_ne!(lifted["source_snapshot_id"], set["source_snapshot_id"]);

    drop(client);
    host.close().expect("close the host");
}

/// `INSTANCE`'s record under `key`, as the scripted Runtime answers it, observed before any read.
fn scripted_record(key: &str) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: INSTANCE.to_owned(),
        },
        key: key.to_owned(),
        content: FactContent::Inline {
            value: FactValue::Integer(1),
        },
        observed_at_unix_ms: 1,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "detector.fixture".to_owned(),
        source_snapshot_id: format!("snapshot:factp-{key}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

/// A page of `INSTANCE` holding the records of `keys`, read at 1, whose view held `view_records`,
/// with its last record as the next cursor when `more`.
fn scripted_page(
    request: &RuntimeRequest,
    keys: &[&str],
    view_records: u32,
    more: bool,
) -> ScriptedAnswer {
    let records = keys
        .iter()
        .copied()
        .map(scripted_record)
        .collect::<Vec<_>>();
    let next = records.last().filter(|_| more).map(InstanceFactCursor::of);
    ScriptedAnswer::completed(
        request,
        RuntimeResult::InstanceFactSnapshot {
            snapshot: Box::new(InstanceFactView {
                instance_alias: INSTANCE.to_owned(),
                server_id: None,
                game_id: None,
                records,
            }),
            source: RuntimeStateSource {
                instance_facts: None,
                runtime_facts: None,
                ledger_committed_head: 1,
                sampled_started_at_unix_ms: 1,
                sampled_completed_at_unix_ms: 1,
            },
            records_total: None,
            page: Some(Box::new(InstanceFactPageAnswer { view_records, next })),
        },
    )
}

// l2, fix round 1 (rulings 1 and 4): the read without a page is refused past the frame, so the
// Lab's `facts` reads the pages. The view held a, c and e when the first page (a, c) was read; b
// entered behind its cursor before the second page (e), which counts four records. The answer is
// the records the pages answered, once and in order, without b, and the merge says so: one
// warning, `instance_facts_view_changed`.
#[test]
fn factp_l2_a_view_that_changed_between_its_pages_is_answered_with_its_warning() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(owner_epoch, vec![instance(INSTANCE, None)]))
                .request(|request| {
                    let too_large = Code::relayed("instance_fact_snapshot_too_large_for_frame")
                        .expect("a registered code");
                    ScriptedAnswer::failed(
                        request,
                        RuntimeReceiptState::Denied,
                        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                            .receipt_outcome(Some(too_large), None),
                    )
                })
                .request(|request| {
                    scripted_page(
                        request,
                        &["inventory.factp_a", "inventory.factp_c"],
                        3,
                        true,
                    )
                })
                .request(|request| scripted_page(request, &["inventory.factp_e"], 4, false)),
        ]
    });
    let client = connect(root.path());
    let answered = facts::read(
        &client,
        &facts::FactsRequest::Instance {
            selector: INSTANCE.to_owned(),
            key_prefix: None,
        },
    )
    .expect("the Lab's facts of the instance");
    drop(client);
    let expected = [
        "inventory.factp_a",
        "inventory.factp_c",
        "inventory.factp_e",
    ]
    .into_iter()
    .map(scripted_record)
    .collect::<Vec<_>>();
    assert_eq!(
        answered.answer["snapshot"]["records"],
        serde_json::to_value(&expected).expect("the records as JSON"),
        "every record the pages answered, once and in order"
    );
    assert_eq!(
        (
            &answered.answer["records_total"],
            &answered.answer["records_kept"]
        ),
        (&json!(3), &json!(3))
    );
    assert_eq!(
        answered
            .warnings
            .iter()
            .map(|warning| warning.code().as_str())
            .collect::<Vec<_>>(),
        vec!["instance_facts_view_changed"]
    );
    let received = runtime.finish();
    assert!(received.unscripted.is_empty(), "{:?}", received.unscripted);
    let pages = received.connections[0]
        .requests
        .iter()
        .filter_map(|request| match request.operation() {
            RuntimeOperation::InstanceFactSnapshot { page, .. } => Some(page.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        pages,
        vec![
            None,
            Some(InstanceFactPage::default()),
            Some(InstanceFactPage {
                after: Some(InstanceFactCursor::of(&scripted_record(
                    "inventory.factp_c"
                ))),
            }),
        ]
    );
}
