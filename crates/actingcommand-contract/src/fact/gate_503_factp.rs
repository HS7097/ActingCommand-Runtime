// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #503 FACT-P (since 0.12.105, `runtime-client` 16; register §1.563;
// `contracts/instance-fact-store.md`, "The frame bound with long lists"): the instance fact read's
// request member `page` and its answer member `page`. Without the request member the request and
// the answer serialize as before (LB1-6 of `gate_428_s168_lb1a`, whose literals only name the new
// member's `None`). With it the request names `page` and its cursor, a record's place by key and
// scope, and a cursor that names no instance fact key is refused `invalid_fact_key`; a receipt that
// carries a page is valid only when the page's view holds the records it answers and no more than
// the records before the prefix, and when its next page starts at its last record. Every expected
// value is the contract's; the records are made up.

use super::*;
use crate::{
    EventActor, EventSource, IdentifierIssuer, RuntimeOperation, RuntimeReceipt,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult, RuntimeStateSource,
};
use serde_json::json;

const INSTANCE: &str = "instance-a";

// One instance record of `key`, valid for a day from the detector contract.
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

fn read(key_prefix: Option<&str>, page: Option<InstanceFactPage>) -> RuntimeOperation {
    RuntimeOperation::InstanceFactSnapshot {
        instance: INSTANCE.to_owned(),
        key_prefix: key_prefix.map(str::to_owned),
        page,
    }
}

// The answer of one page holding `records`, with `records_total` and `page`.
fn answer(
    records: Vec<FactRecord>,
    records_total: Option<u32>,
    page: InstanceFactPageAnswer,
) -> RuntimeResult {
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
            ledger_committed_head: 0,
            sampled_started_at_unix_ms: 1,
            sampled_completed_at_unix_ms: 2,
        },
        records_total,
        page: Some(Box::new(page)),
    }
}

// The request member: `page: {}` asks for the first page, `page: {after}` for the records after a
// place; each round-trips and validates. A cursor whose key is no instance fact key is refused
// `invalid_fact_key` at the request's validation. A place precedes exactly the records after it,
// by key, then by scope.
#[test]
fn factp_c1_the_request_names_its_page_only_when_asked_and_its_cursor_is_a_place() {
    let first = read(None, Some(InstanceFactPage::default()));
    assert_eq!(
        serde_json::to_value(&first).expect("request JSON"),
        json!({"operation": "instance_fact_snapshot", "instance": INSTANCE, "page": {}})
    );
    first.validate().expect("a first page");

    let after = InstanceFactCursor::of(&record("inventory.factp_b"));
    let next = read(
        Some("inventory."),
        Some(InstanceFactPage {
            after: Some(after.clone()),
        }),
    );
    let wire = serde_json::to_value(&next).expect("request JSON");
    assert_eq!(
        wire["page"],
        json!({"after": {"key": "inventory.factp_b",
                         "scope": {"kind": "instance", "instance_id": INSTANCE}}})
    );
    let round: RuntimeOperation = serde_json::from_value(wire).expect("the request decodes");
    assert!(round == next, "the request round-trips");
    next.validate().expect("a next page");

    let refused = read(
        None,
        Some(InstanceFactPage {
            after: Some(InstanceFactCursor {
                key: "no_family".to_owned(),
                scope: after.scope.clone(),
            }),
        }),
    )
    .validate()
    .expect_err("a cursor of no fact key");
    assert_eq!(
        refused.code().as_str(),
        SanitizationCode::InvalidFactKey.as_str()
    );

    assert!(!after.precedes(&record("inventory.factp_a")));
    assert!(!after.precedes(&record("inventory.factp_b")));
    assert!(after.precedes(&record("inventory.factp_c")));
    let mut game = record("inventory.factp_b");
    game.scope = FactScope::Game {
        game_id: "game-a".to_owned(),
    };
    assert!(
        after.precedes(&game),
        "a wider scope comes after at one key"
    );
}

// The answer member: a receipt carrying a page names `page` with the view's count and the next
// cursor; it is refused when the view holds fewer records than it answers, when the records
// before the prefix are fewer than the view's, and when the next page would not start at its last
// record.
#[test]
fn factp_c2_a_page_answer_is_valid_only_when_it_ends_at_its_own_last_record() {
    let records = vec![record("inventory.factp_a"), record("inventory.factp_b")];
    let first = InstanceFactCursor::of(&records[0]);
    let last = InstanceFactCursor::of(&records[1]);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1_000,
        read(Some("inventory."), Some(InstanceFactPage::default())),
    )
    .expect("a request");
    let receipt = |records_total: Option<u32>, page: InstanceFactPageAnswer| {
        RuntimeReceipt::success(
            &request,
            RuntimeReceiptState::Completed,
            None,
            answer(records.clone(), records_total, page),
        )
    };

    let valid = receipt(
        Some(9),
        InstanceFactPageAnswer {
            view_records: 5,
            next: Some(last.clone()),
        },
    )
    .expect("a page with a next page");
    let wire = serde_json::to_value(&valid).expect("receipt JSON");
    assert_eq!(
        wire["result"]["page"],
        json!({"view_records": 5,
               "next": {"key": "inventory.factp_b",
                        "scope": {"kind": "instance", "instance_id": INSTANCE}}})
    );
    assert_eq!(wire["result"]["records_total"], json!(9));
    receipt(
        Some(2),
        InstanceFactPageAnswer {
            view_records: 2,
            next: None,
        },
    )
    .expect("the last page");

    for (case, records_total, page) in [
        (
            "a view smaller than the page",
            Some(9),
            InstanceFactPageAnswer {
                view_records: 1,
                next: None,
            },
        ),
        (
            "a view larger than the records before the prefix",
            Some(3),
            InstanceFactPageAnswer {
                view_records: 4,
                next: None,
            },
        ),
        (
            "a next page that starts before the last record",
            Some(9),
            InstanceFactPageAnswer {
                view_records: 5,
                next: Some(first.clone()),
            },
        ),
    ] {
        let refused = receipt(records_total, page).expect_err(case);
        assert_eq!(
            refused.code().as_str(),
            SanitizationCode::InvalidFactSnapshot.as_str(),
            "{case}"
        );
    }
}
