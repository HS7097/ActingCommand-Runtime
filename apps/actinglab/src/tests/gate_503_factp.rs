// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #503 FACT-P (0.12.105; register §1.563; contracts/instance-fact-store.md, "The frame
// bound with long lists"; contracts/lab-operations.json, the rows facts, remedy and remedy lift):
// the Lab's reads of an instance whose facts pass one frame, against a Runtime host started here
// with its frame lowered by the seam `with_maximum_frame_bytes` and the authoring tests' fake
// instance (no device, no policy section, so its facts are its own). No clock is read here: the
// padding is observed at the time `remedy set` wrote its record.
// - The instance's read without a page is refused (`instance_fact_snapshot_too_large_for_frame`).
// - The Lab's `facts` of the instance reads every page and answers the whole view as before:
//   every record once, in the view's order, the records the host's store holds, and
//   `records_total` and `records_kept` their count.
// - `remedy get` and `remedy lift` ask the remedy key's records alone and answer: `get` the record
//   `remedy set` wrote, in effect; `lift` a new observation naming the record it replaced.

use actingcommand_contract::{
    EventActor, EventSource, FactContent, FactRecord, FactScalar, FactScope, FactTtlPolicy,
    FactTtlSource, FactValue, IdentifierIssuer, InstanceFactContext,
};
use actingcommand_lab_ops::{facts, remedy};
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

/// A padding record of the instance, observed at `observed_at_unix_ms`, living a minute.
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
        expires_at_unix_ms: Some(observed_at_unix_ms + 60_000),
        ttl_policy: Some(FactTtlPolicy {
            minimum_ms: 1_000,
            maximum_ms: 120_000,
            source: FactTtlSource::DetectorContract,
        }),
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
    let answer = facts::read(
        &client,
        &facts::FactsRequest::Instance {
            selector: ALIAS.to_owned(),
            key_prefix: None,
        },
    )
    .expect("the Lab's facts of the instance");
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
