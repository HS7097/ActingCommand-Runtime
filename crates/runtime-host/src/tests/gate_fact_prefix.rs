// SPDX-License-Identifier: AGPL-3.0-only

// FACT-PREFIX (`runtime-client` 27; contracts/runtime-fact-store.md, "Read operation";
// contracts/component-interfaces.md, the `runtime-client` row of revision 27), the host's half, on
// a host whose frame is lowered by the seam `with_maximum_frame_bytes`, on a manual Runtime clock.
// Nothing sleeps and no clock is read here. The store holds, beside what the host records itself,
// one Runtime-scoped record and two records of the instance, kept by three prefixes: a whole key
// and the starts of two keys of the instance's families.
// - p1: before the padding the whole read fits. A read by the prefixes answers, record for record,
//   the whole read's records kept by the same prefixes, the Runtime's and the instance's alike, in
//   the same order; its snapshot header follows the whole read's ([`header_follows`]), its
//   `config_version` is the whole read's, and its `records_total` the whole read's count when no
//   append came between them. The whole read carries no `records_total`.
// - p2: with the padding, Runtime-scoped records together past the frame, the whole read is refused
//   (`runtime_fact_snapshot_too_large_for_frame`). The read by the prefixes still answers the same
//   three records, its header following the host's own image's and its `records_total` the store's
//   count as that image counts it when no append came between them, and the settings' version it
//   answered before the padding; a read whose prefixes keep the padding too is refused past the
//   frame as the whole read is.
// Fix round 1 (the independent review's B4): the host records facts of its own (an instance's
// backend self-check among them), so a ledger append may come between two reads. A header is held
// to itself (`snapshot_id` its `ledger_position`, part 1 of 1) and to the earlier read's (its
// position and time never before them), and is the earlier read's only when no append came
// between; the kept records are compared exactly, as before.

use super::*;
use actingcommand_contract::{RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot};

/// The host's frame: it holds the store the host records itself and the three kept records, not the
/// padding.
const FRAME_BYTES: usize = 32_768;
/// The padding: Runtime-scoped records of a 900-byte string each, more than one frame together.
const PADDING: usize = 48;
const PAD_PREFIX: &str = "host.fact_prefix_pad_";
/// The kept records' keys: a Runtime-scoped one and two of the instance.
const RUNTIME_KEY: &str = "host.fact_prefix_kept";
const INSTANCE_KEYS: [&str; 2] = ["backend.fact_prefix_kept.a", "task.fact_prefix_kept"];
/// The read's prefixes: the Runtime-scoped key whole, and the starts of the instance's two keys.
const PREFIXES: [&str; 3] = [RUNTIME_KEY, "backend.fact_prefix_", "task.fact_prefix_"];

/// A host of the policy instance `instance` on the fixture's manual clock whose frame carries
/// [`FRAME_BYTES`].
fn framed_host(root: &TempDir, instance: InstanceId) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_maximum_frame_bytes(FRAME_BYTES),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("the runtime host")
}

/// One runtime fact of `scope` under `key`, observed at the fixture's time, with no lifetime.
fn fact(scope: RuntimeFactScope, key: &str, value: ContractFactValue) -> RuntimeFactRecord {
    RuntimeFactRecord {
        scope,
        key: key.to_owned(),
        value,
        observed_at_unix_ms: POLICY_NOW_UNIX_MS,
        source: OriginModule::Policy,
        ttl_ms: None,
    }
}

/// The three records the prefixes keep: the Runtime's, then the instance's two.
fn record_kept(host: &RuntimeHost, instance: InstanceId) {
    host.record_runtime_fact_for_test(fact(
        RuntimeFactScope::Runtime,
        RUNTIME_KEY,
        ContractFactValue::String("runtime".to_owned()),
    ))
    .expect("the Runtime's record");
    for key in INSTANCE_KEYS {
        host.record_runtime_fact_for_test(fact(
            RuntimeFactScope::Instance {
                instance_id: instance,
            },
            key,
            ContractFactValue::Integer(1),
        ))
        .expect("a record of the instance");
    }
}

fn record_padding(host: &RuntimeHost) {
    for index in 0..PADDING {
        host.record_runtime_fact_for_test(fact(
            RuntimeFactScope::Runtime,
            &format!("{PAD_PREFIX}{index:02}"),
            ContractFactValue::String("x".repeat(900)),
        ))
        .expect("a padding record");
    }
}

/// The snapshot, `config_version` and `records_total` of a completed fact read.
fn answered(receipt: &RuntimeReceipt) -> (RuntimeFactSnapshot, Option<u64>, Option<u32>) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        receipt.outcome()
    );
    let Some(RuntimeResult::RuntimeFactSnapshot {
        snapshot,
        config_version,
        records_total,
    }) = receipt.result()
    else {
        panic!("a runtime fact snapshot, got {:?}", receipt.result());
    };
    (snapshot.clone(), *config_version, *records_total)
}

/// The snapshot's header: everything but its records.
fn header(snapshot: &RuntimeFactSnapshot) -> RuntimeFactSnapshot {
    RuntimeFactSnapshot {
        records: Vec::new(),
        ..snapshot.clone()
    }
}

/// Fix round 1 (B4): the header of `snapshot`, a read answered after `earlier` on the same host,
/// with its `records_total` `total`: it holds together (`snapshot_id` its `ledger_position`, part
/// 1 of 1, `earlier`'s schema) and neither its position nor its time is before `earlier`'s. When
/// no ledger append came between the two (the same position) it is `earlier`'s header and `total`
/// is `earlier_count`, the records `earlier` held.
#[track_caller]
fn header_follows(
    snapshot: &RuntimeFactSnapshot,
    total: Option<u32>,
    earlier: &RuntimeFactSnapshot,
    earlier_count: usize,
) {
    assert_eq!(
        snapshot.snapshot_id, snapshot.ledger_position,
        "the snapshot id is its sealing's sequence"
    );
    assert_eq!((snapshot.part, snapshot.parts), (1, 1));
    assert_eq!(snapshot.schema_version, earlier.schema_version);
    assert!(
        snapshot.ledger_position >= earlier.ledger_position,
        "the position never goes back: {} after {}",
        snapshot.ledger_position,
        earlier.ledger_position
    );
    assert!(
        snapshot.taken_at_unix_ms >= earlier.taken_at_unix_ms,
        "the time never goes back: {} after {}",
        snapshot.taken_at_unix_ms,
        earlier.taken_at_unix_ms
    );
    if snapshot.ledger_position == earlier.ledger_position {
        assert_eq!(
            header(snapshot),
            header(earlier),
            "no append between them: the same header"
        );
        assert_eq!(
            total,
            Some(u32::try_from(earlier_count).expect("a record count")),
            "no append between them: the same store's records"
        );
    }
}

/// `records` kept by [`PREFIXES`], as a client keeps them: a record whose key starts with any one.
fn kept(records: &[RuntimeFactRecord]) -> Vec<RuntimeFactRecord> {
    records
        .iter()
        .filter(|record| PREFIXES.iter().any(|prefix| record.key.starts_with(prefix)))
        .cloned()
        .collect()
}

/// The keys of `records` with whether each is the Runtime's.
fn keys(records: &[RuntimeFactRecord]) -> Vec<(&str, bool)> {
    records
        .iter()
        .map(|record| {
            (
                record.key.as_str(),
                record.scope == RuntimeFactScope::Runtime,
            )
        })
        .collect()
}

fn the_three_records(records: &[RuntimeFactRecord]) {
    let mut found = keys(records);
    found.sort_unstable();
    assert_eq!(
        found,
        [
            (INSTANCE_KEYS[0], false),
            (RUNTIME_KEY, true),
            (INSTANCE_KEYS[1], false),
        ],
        "the Runtime's record and the instance's two"
    );
}

#[test]
fn fact_prefix_p1_a_read_by_prefixes_is_the_whole_reads_records_kept_with_its_header_and_version() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = framed_host(&root, instance);
    record_kept(&host, instance);
    let mut client = TestClient::connect(&host);

    let whole = client.request(RuntimeOperation::runtime_fact_snapshot());
    let (whole, whole_version, whole_total) = answered(&client.send(&whole));
    assert_eq!(whole_total, None, "the whole read carries no records_total");
    let by_prefixes = client.request(RuntimeOperation::runtime_fact_snapshot_by_prefixes(
        &PREFIXES,
    ));
    let (snapshot, version, total) = answered(&client.send(&by_prefixes));

    assert_eq!(
        snapshot.records,
        kept(&whole.records),
        "record for record the whole read's, kept by the same prefixes, in its order"
    );
    the_three_records(&snapshot.records);
    header_follows(&snapshot, total, &whole, whole.records.len());
    assert!(whole_version.is_some(), "the whole read's settings version");
    assert_eq!(
        version, whole_version,
        "the settings' version as the whole read"
    );
    assert!(
        usize::try_from(total.unwrap_or_default()).unwrap_or_default() >= snapshot.records.len(),
        "the store's records before the prefixes: {total:?}"
    );

    drop(client);
    host.close().expect("close the host");
}

#[test]
fn fact_prefix_p2_past_the_frame_the_whole_read_is_refused_and_the_read_by_prefixes_answers() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = framed_host(&root, instance);
    record_kept(&host, instance);
    let mut client = TestClient::connect(&host);
    let before = client.request(RuntimeOperation::runtime_fact_snapshot_by_prefixes(
        &PREFIXES,
    ));
    let (_, version_before, _) = answered(&client.send(&before));
    assert!(version_before.is_some(), "the settings' version");
    record_padding(&host);

    let whole = client.request(RuntimeOperation::runtime_fact_snapshot());
    let refused = client.send(&whole);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied);
    assert_eq!(
        refused.outcome().code().as_str(),
        "runtime_fact_snapshot_too_large_for_frame"
    );

    // The host's own image, sealed as the read seals it, just before the read.
    let image = host.runtime_fact_snapshot().expect("the host's own image");
    let by_prefixes = client.request(RuntimeOperation::runtime_fact_snapshot_by_prefixes(
        &PREFIXES,
    ));
    let (snapshot, version, total) = answered(&client.send(&by_prefixes));
    the_three_records(&snapshot.records);
    assert_eq!(snapshot.records, kept(&image.records));
    header_follows(&snapshot, total, &image, image.records.len());
    assert_eq!(version, version_before, "the settings' version as before");
    assert!(
        usize::try_from(total.unwrap_or_default()).unwrap_or_default() > PADDING,
        "{total:?}"
    );

    let with_padding = client.request(RuntimeOperation::runtime_fact_snapshot_by_prefixes(&[
        RUNTIME_KEY,
        PAD_PREFIX,
    ]));
    let refused = client.send(&with_padding);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied);
    assert_eq!(
        refused.outcome().code().as_str(),
        "runtime_fact_snapshot_too_large_for_frame",
        "kept records past the frame are refused as the whole read is"
    );

    drop(client);
    host.close().expect("close the host");
}
