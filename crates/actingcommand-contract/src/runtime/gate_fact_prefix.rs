// SPDX-License-Identifier: AGPL-3.0-only

// FACT-PREFIX (`runtime-client` 27; contracts/runtime-fact-store.md, "Read operation";
// contracts/component-interfaces.md, the `runtime-client` row of revision 27): the request member
// `RuntimeFactSnapshot.key_prefixes` and the answer member `records_total`.
// - c1: a read without prefixes encodes byte for byte as under revision 26
//   (`{"operation":"runtime_fact_snapshot"}`), alone and in its envelope, and revision 26's encoding
//   decodes into it; a read with prefixes names them under `key_prefixes` and round-trips. An answer
//   without `records_total` names none, as under revision 26; one with it round-trips.
// - c2: 1 to 16 prefixes of 1 to 128 bytes without a control or whitespace character validate, a
//   whole key among them; no prefix, 17 prefixes, an empty one, one of 129 bytes, one with a space
//   and one with a line end are `invalid_runtime_fact_key`, and no request carries them.
// - c3: the request kind as revision 26 declared it (a unit variant of the internally tagged
//   enum, `deny_unknown_fields`) reads a request with prefixes as the whole read, the member passed
//   over: a Runtime of 26 or lower cannot keep the prefixes and answers the whole store, which is
//   why a client sends them only to a Runtime whose manifest declares 27 or later.

use super::*;
use serde_json::{Value, json};

fn wire(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("JSON")
}

fn envelope(operation: RuntimeOperation) -> RuntimeContractResult<RuntimeRequest> {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        operation,
    )
}

fn snapshot() -> crate::RuntimeFactSnapshot {
    crate::RuntimeFactSnapshot {
        schema_version: crate::RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
        ledger_position: 7,
        taken_at_unix_ms: 1,
        snapshot_id: 7,
        part: 1,
        parts: 1,
        records: Vec::new(),
    }
}

/// Fix round 1 (the independent review's B5): the answer kind as revision 26 declared it, the
/// variant with the two members it had, to encode its bytes.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RevisionTwentySixAnswer {
    RuntimeFactSnapshot {
        snapshot: crate::RuntimeFactSnapshot,
        #[serde(skip_serializing_if = "Option::is_none")]
        config_version: Option<u64>,
    },
}

/// Whether `bytes` hold `part` somewhere.
fn holds(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

#[test]
fn fact_prefix_c1_a_read_without_prefixes_is_revision_26s_and_one_with_them_round_trips() {
    let whole = RuntimeOperation::runtime_fact_snapshot();
    let revision_26 = json!({"operation": "runtime_fact_snapshot"});
    assert_eq!(wire(&whole), revision_26, "byte for byte revision 26's");
    // Fix round 1 (B5): the bytes themselves, alone and in the envelope.
    let revision_26_bytes: &[u8] = br#"{"operation":"runtime_fact_snapshot"}"#;
    assert_eq!(
        serde_json::to_vec(&whole).expect("the whole read's bytes"),
        revision_26_bytes,
        "byte for byte revision 26's"
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(revision_26.clone())
            .expect("revision 26's read decodes")
            == whole
    );
    whole.validate().expect("the whole read");
    let whole_envelope = envelope(whole).expect("the whole read's envelope");
    assert_eq!(wire(&whole_envelope)["operation"], revision_26);
    let envelope_bytes = serde_json::to_vec(&whole_envelope).expect("the envelope's bytes");
    assert!(
        holds(
            &envelope_bytes,
            br#""operation":{"operation":"runtime_fact_snapshot"}"#
        ),
        "{}",
        String::from_utf8_lossy(&envelope_bytes)
    );
    assert!(
        !holds(&envelope_bytes, b"key_prefixes"),
        "{}",
        String::from_utf8_lossy(&envelope_bytes)
    );

    let by_prefixes = RuntimeOperation::runtime_fact_snapshot_by_prefixes(&[
        "config.parameters.",
        "host.config_overrides",
    ]);
    let encoded = wire(&by_prefixes);
    assert_eq!(
        encoded,
        json!({
            "operation": "runtime_fact_snapshot",
            "key_prefixes": ["config.parameters.", "host.config_overrides"],
        })
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(encoded.clone()).expect("the read decodes")
            == by_prefixes
    );
    by_prefixes.validate().expect("two prefixes");
    assert_eq!(
        wire(&envelope(by_prefixes).expect("the read's envelope"))["operation"],
        encoded
    );

    let answer = RuntimeResult::RuntimeFactSnapshot {
        snapshot: snapshot(),
        config_version: Some(3),
        records_total: None,
    };
    let encoded = wire(&answer);
    assert!(encoded.get("records_total").is_none(), "{encoded}");
    assert_eq!(encoded["config_version"], json!(3));
    // Fix round 1 (B5): byte for byte revision 26's answer.
    assert_eq!(
        serde_json::to_vec(&answer).expect("the answer's bytes"),
        serde_json::to_vec(&RevisionTwentySixAnswer::RuntimeFactSnapshot {
            snapshot: snapshot(),
            config_version: Some(3),
        })
        .expect("revision 26's answer's bytes"),
        "byte for byte revision 26's answer"
    );
    let kept = RuntimeResult::RuntimeFactSnapshot {
        snapshot: snapshot(),
        config_version: Some(3),
        records_total: Some(40),
    };
    let encoded = wire(&kept);
    assert_eq!(encoded["records_total"], json!(40));
    assert_eq!(
        serde_json::from_value::<RuntimeResult>(encoded).expect("the answer decodes"),
        kept
    );
}

#[test]
fn fact_prefix_c2_prefixes_within_their_bounds_validate_and_others_are_refused() {
    let read = |prefixes: Vec<String>| RuntimeOperation::RuntimeFactSnapshot {
        key_prefixes: Some(prefixes),
    };
    for prefixes in [
        vec!["c".to_owned()],
        vec!["host.config_overrides".to_owned()],
        vec!["a".repeat(crate::MAX_RUNTIME_FACT_KEY_BYTES)],
        (0..crate::MAX_RUNTIME_FACT_KEY_PREFIXES)
            .map(|index| format!("task.p{index}."))
            .collect(),
    ] {
        read(prefixes.clone())
            .validate()
            .unwrap_or_else(|error| panic!("{prefixes:?}: {error}"));
    }
    for prefixes in [
        Vec::new(),
        (0..=crate::MAX_RUNTIME_FACT_KEY_PREFIXES)
            .map(|index| format!("task.p{index}."))
            .collect(),
        vec![String::new()],
        vec!["a".repeat(crate::MAX_RUNTIME_FACT_KEY_BYTES + 1)],
        vec!["config. parameters".to_owned()],
        vec!["config.\n".to_owned()],
    ] {
        let refused = read(prefixes.clone())
            .validate()
            .expect_err("prefixes out of bounds");
        assert_eq!(
            refused.code().as_str(),
            "invalid_runtime_fact_key",
            "{prefixes:?}"
        );
        assert!(envelope(read(prefixes)).is_err(), "no request carries them");
    }
}

/// The request kind as revision 26 declared it: a unit variant of the internally tagged enum.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum RevisionTwentySix {
    RuntimeFactSnapshot,
}

#[test]
fn fact_prefix_c3_a_reader_of_revision_26_reads_a_read_by_prefixes_as_the_whole_read() {
    for operation in [
        RuntimeOperation::runtime_fact_snapshot(),
        RuntimeOperation::runtime_fact_snapshot_by_prefixes(&["config.parameters."]),
    ] {
        assert_eq!(
            serde_json::from_value::<RevisionTwentySix>(wire(&operation))
                .expect("revision 26 decodes the request"),
            RevisionTwentySix::RuntimeFactSnapshot,
            "the member is passed over"
        );
    }
}
