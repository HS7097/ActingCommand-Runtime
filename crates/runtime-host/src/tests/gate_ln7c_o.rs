// SPDX-License-Identifier: AGPL-3.0-only

//! #422 LN-7c O, the host's half (`contracts/ledger-store.md`, "Open, ownership and append
//! durability"). Since 0.12.193 the ledger open tells the owner of a start that failed before its
//! start record by that owner's first record: the first its writer captured, the start's capacity
//! sample. The host's start order gives it that, not the ledger: a record captured before the
//! capacity sample, or an owner record written before it, makes the opens after a failed start
//! read every owner record of the history again. Here real starts write the ledger: three whole
//! ones, one that fails at its listener (after its capacity sample and its prior-epoch closes,
//! before its start record), and the one after it, whose own open is bounded.

use super::*;
use actingcommand_contract::{OwnerEpoch, RuntimePayload, RuntimeStartReport, RuntimeStateFact};
use std::net::{Ipv4Addr, TcpListener};

/// The owner epoch `event` names as the ledger's open reads it: a capacity sample's, a
/// runtime-state fact's or a lifecycle observation's.
fn named_owner(event: &PersistedEvent) -> Option<OwnerEpoch> {
    let payload = event.payload();
    if let Some(capacity) = payload
        .performance_summary()
        .and_then(|summary| summary.capacity())
    {
        return Some(capacity.owner_epoch);
    }
    if let Some(fact) = payload.runtime_state() {
        return Some(match fact {
            RuntimeStateFact::Observed { state, .. } => state.owner_epoch(),
            RuntimeStateFact::MonitorImported { owner_epoch, .. }
            | RuntimeStateFact::MonitorChanged { owner_epoch, .. } => *owner_epoch,
        });
    }
    match payload {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(observed)) => {
            Some(observed.owner_epoch())
        }
        _ => None,
    }
}

/// The Runtime's report of its own start.
fn start_report(host: &RuntimeHost) -> RuntimeStartReport {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::start_report());
    let receipt = client.send(&request);
    let Some(RuntimeResult::StartReport { report }) = receipt.result() else {
        panic!("expected the start report: {receipt:?}");
    };
    (**report).clone()
}

#[test]
fn ln7c_o_every_starts_first_owner_record_is_its_capacity_sample_the_first_it_captured() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let start = |config: RuntimeHostConfig| {
        RuntimeHost::start(
            config,
            Arc::new(FakeProvider::one(
                "node.a",
                instance,
                Arc::new(FakeState::default()),
            )),
        )
    };
    for _ in 0..3 {
        start(config(&root))
            .expect("a whole start")
            .close()
            .expect("close the host");
    }
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a taken port");
    let failed = start(config(&root).with_bind_address(taken.local_addr().expect("its address")))
        .err()
        .expect("a start whose port is taken fails");
    assert_eq!(failed.code(), "runtime_bind_failed", "{failed:?}");
    drop(taken);

    let host = start(config(&root)).expect("the start after the failed one");
    assert_eq!(
        start_report(&host).open.owner_read_full,
        None,
        "its open's owner read is bounded"
    );
    let records = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger records");
    host.close().expect("close the host");
    let started = records
        .iter()
        .filter(|event| {
            matches!(
                event.event_type(),
                EventType::RuntimeStarted | EventType::RuntimeTakeover
            )
        })
        .count();
    assert_eq!(started, 4, "the failed start wrote no start record");
    // The first record of each owner, in ledger order.
    let mut firsts = Vec::<(OwnerEpoch, &PersistedEvent)>::new();
    for event in &records {
        if let Some(owner) = named_owner(event)
            && !firsts.iter().any(|(known, _)| *known == owner)
        {
            firsts.push((owner, event));
        }
    }
    assert_eq!(firsts.len(), 5, "one owner a start, the failed one's too");
    for (start, (_, first)) in firsts.iter().enumerate() {
        assert!(
            first
                .payload()
                .performance_summary()
                .is_some_and(|summary| summary.capacity().is_some()),
            "start {start}: its first owner record is its capacity sample: {first:?}"
        );
        assert_eq!(
            first.capture().map(|capture| capture.capture_seq),
            Some(1),
            "start {start}: its first owner record is the first it captured"
        );
    }
}
