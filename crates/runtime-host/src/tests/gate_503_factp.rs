// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #503 FACT-P (0.12.105; register §1.563; contracts/instance-fact-store.md, "The frame
// bound with long lists"; contracts/runtime-interface.md, "A batch larger than one frame" and "An
// answer larger than one frame"; `runtime-client` 16), the host's half, on hosts whose frame is
// lowered by the seam `with_maximum_frame_bytes`, on a manual Runtime clock. Nothing sleeps and no
// clock is read here.
//
// - h1: an instance whose view passes one frame is refused whole as before
//   (`instance_fact_snapshot_too_large_for_frame`, the refusal of `gate_428_s168_lb1a`'s LB1-6);
//   asked in pages it is answered page by page, each within the frame, each with the view's count
//   and its last record as the next cursor but the last page, and the pages together are the view
//   the store holds, in its order; with a key prefix the pages hold the prefix's records with
//   `records_total`; a cursor at the view's last record answers no record and no next page.
// - h2: a subscription batch of events that together pass one frame is cut before the first event
//   that does not fit, and the batches read on from each `next_cursor` answer every fact
//   publication once, in the ledger's order.
// - h3: a read whose answer passes the frame (an event page of the fact publications with their
//   payloads) is answered Denied `runtime_read_too_large_for_frame` with `actual_bytes` and
//   `limit_bytes` and nothing of the page, instead of a connection ended without a receipt, and
//   the same connection answers the next read.
// Fix round 1 (rulings 3 and 6):
// - h1 and h5 take their frame from sizes measured on a host of a full frame
//   (`measured_view_frame`), so that a member another slice adds to a receipt or a record moves
//   the frame with it.
// - h4: one fact publication whose event alone passes the frame: the subscription that reaches it
//   is Denied `runtime_read_too_large_for_frame` naming that event's sequence (`ledger_sequence`),
//   and the same connection answers the next read.
// - h5: a record that enters the store behind the cursor between two pages is not answered by the
//   pages after it, every record that stayed is answered once and in order, and the later pages'
//   view count says the view grew.

use super::*;
use actingcommand_contract::{
    FactScalar, InstanceFactCursor, InstanceFactPage, InstanceFactPageAnswer,
    RuntimeSubscriptionRequest, SubscriptionCursor,
};
use serde::Serialize;

/// The frame of the host h1 and h5 measure their frame on: a full frame, which the whole view fits.
const MEASURING_FRAME_BYTES: usize = 1024 * 1024;
/// What a page's envelope may take beyond the envelope measured with no record: its next cursor
/// and the digits that differ between two hosts.
const ENVELOPE_MARGIN_BYTES: usize = 512;
/// The frame of h2, h3 and h4: it holds some of the padding's publications with their payloads.
const EVENT_FRAME_BYTES: usize = 16_384;
/// The padding: records of a 900-byte string each, under one prefix.
const PADDING: usize = 16;
const PAD_PREFIX: &str = "inventory.factp_pad_";
/// Bounds the pages and batches a loop reads.
const MAX_READS: usize = 64;
const SERVER: &str = "fixture-server-a";
const GAME: &str = "fixture-game-a";

/// One page as the read answered it: its records, `records_total` and its page member.
type Page = (Vec<FactRecord>, Option<u32>, InstanceFactPageAnswer);

/// A host of the policy instance on the fixture's manual clock whose frame carries `frame_bytes`.
fn framed_host(root: &TempDir, frame_bytes: usize) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_maximum_frame_bytes(frame_bytes),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("the runtime host")
}

/// Publishes the padding, one record a publication, observed at the fixture's time.
fn publish_padding(host: &RuntimeHost) {
    for index in 0..PADDING {
        host.publish_fact(stored_fact(
            FactScope::Instance {
                instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
            },
            &format!("{PAD_PREFIX}{index:02}"),
            ContractFactValue::String("x".repeat(900)),
            &format!("snapshot:factp-pad-{index}"),
            Vec::new(),
        ))
        .expect("a padding record");
    }
}

fn context() -> InstanceFactContext {
    InstanceFactContext {
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        server_id: SERVER.to_owned(),
        game_id: GAME.to_owned(),
    }
}

/// The instance fact read of the policy instance, as a client sends it.
fn fact_read(
    client: &TestClient,
    key_prefix: Option<&str>,
    page: Option<InstanceFactPage>,
) -> RuntimeRequest {
    client.request(RuntimeOperation::InstanceFactSnapshot {
        instance: POLICY_INSTANCE_ALIAS.to_owned(),
        key_prefix: key_prefix.map(str::to_owned),
        page,
    })
}

/// The records, `records_total` and page member of a completed page.
fn paged(receipt: &RuntimeReceipt) -> Page {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        receipt.outcome()
    );
    let Some(RuntimeResult::InstanceFactSnapshot {
        snapshot,
        records_total,
        page: Some(page),
        ..
    }) = receipt.result()
    else {
        panic!("an instance fact page, got {:?}", receipt.result());
    };
    (snapshot.records.clone(), *records_total, (**page).clone())
}

/// Every page of the read with `key_prefix`, from the first, each after the page before's next
/// cursor, until a page names none.
fn read_pages(client: &mut TestClient, key_prefix: Option<&str>) -> Vec<Page> {
    read_pages_after(client, key_prefix, None)
}

/// Every page of the read with `key_prefix` after `after`, each after the page before's next
/// cursor, until a page names none.
fn read_pages_after(
    client: &mut TestClient,
    key_prefix: Option<&str>,
    mut after: Option<InstanceFactCursor>,
) -> Vec<Page> {
    let mut pages = Vec::new();
    for _ in 0..MAX_READS {
        let request = fact_read(client, key_prefix, Some(InstanceFactPage { after }));
        let page = paged(&client.send(&request));
        after = page.2.next.clone();
        pages.push(page);
        if after.is_none() {
            return pages;
        }
    }
    panic!("more than {MAX_READS} pages: {pages:?}");
}

/// The bytes `value` takes encoded as a frame carries it.
fn encoded(value: &impl Serialize) -> usize {
    serde_json::to_vec(value).expect("encode the value").len()
}

/// Fix round 1 (ruling 6): the frame of h1 and h5, from sizes measured on a host of a full frame
/// holding the same records: the receipt of a page that holds no record (its envelope, `E`), the
/// largest padding record (`R`) and the whole view's receipt (`W`). A page holds at most three
/// quarters of its host's frame in records, so on a frame of `4 (E + R + margin)` every page's
/// receipt keeps a quarter of the frame, more than its envelope and next cursor take, however a
/// receipt or a record grows; and the whole view's receipt still passes the frame (asserted).
fn measured_view_frame() -> usize {
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(&root, MEASURING_FRAME_BYTES);
    publish_padding(&host);
    let mut client = TestClient::connect(&host);
    let request = fact_read(&client, None, None);
    let whole = client.send(&request);
    let Some(RuntimeResult::InstanceFactSnapshot { snapshot, .. }) = whole.result() else {
        panic!("the whole view on a full frame, got {:?}", whole.outcome());
    };
    let record_bytes = snapshot
        .records
        .iter()
        .filter(|record| record.key.starts_with(PAD_PREFIX))
        .map(encoded)
        .max()
        .expect("a padding record");
    let last = snapshot
        .records
        .last()
        .map(InstanceFactCursor::of)
        .expect("a last record");
    let whole_bytes = encoded(&whole);
    let request = fact_read(&client, None, Some(InstanceFactPage { after: Some(last) }));
    let empty = client.send(&request);
    let (records, _, _) = paged(&empty);
    assert!(records.is_empty(), "{records:?}");
    let envelope_bytes = encoded(&empty);
    drop(client);
    host.close().expect("close the measuring host");
    let frame = 4 * (envelope_bytes + record_bytes + ENVELOPE_MARGIN_BYTES);
    assert!(
        whole_bytes > frame,
        "the whole view's receipt ({whole_bytes} bytes) passes the measured frame ({frame} bytes)"
    );
    frame
}

/// A record of the policy instance under `key` whose one row of twenty-four 900-byte fields makes
/// its publication's event alone pass a frame of `EVENT_FRAME_BYTES`.
fn wide_record(key: &str) -> FactRecord {
    let row = (0..24)
        .map(|index| (format!("f{index:02}"), FactScalar::String("w".repeat(900))))
        .collect::<BTreeMap<_, _>>();
    stored_fact(
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        key,
        ContractFactValue::RecordList(vec![row]),
        "snapshot:factp-wide",
        Vec::new(),
    )
}

/// The ledger's last sequence.
fn head(host: &RuntimeHost) -> u64 {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger")
        .iter()
        .map(PersistedEvent::sequence)
        .max()
        .unwrap_or(0)
}

fn published() -> EventQuery {
    EventQuery {
        event_type: Some(EventType::FactPublished),
        ..EventQuery::default()
    }
}

/// The sequences of the fact publications after `before`, in the ledger's order.
fn published_after(host: &RuntimeHost, before: u64) -> Vec<u64> {
    let mut sequences = host
        .query_persisted_events_for_test(published())
        .expect("the fact publications")
        .iter()
        .map(PersistedEvent::sequence)
        .filter(|sequence| *sequence > before)
        .collect::<Vec<_>>();
    sequences.sort_unstable();
    sequences
}

/// A subscription of the fact publications after `after`, their payloads whole, at most 256.
fn subscribe(after: SubscriptionCursor) -> RuntimeOperation {
    RuntimeOperation::SubscribeEvents {
        request: RuntimeSubscriptionRequest::new(
            published(),
            ProjectionProfile::Forensic,
            after,
            1_000,
            256,
        )
        .expect("a subscription request"),
    }
}

// h1, ruling 1: without a page the read is refused whole, as before; in pages every page is
// answered, each with the view's count and, but the last, its last record as the next cursor,
// and the pages together are the store's view in its order; with a prefix, the prefix's records
// and `records_total`; a cursor at the last record answers nothing more. Fix round 1 (ruling 6):
// on the frame measured for the same records, not a fixed one.
#[test]
fn factp_h1_an_instance_over_the_frame_is_answered_in_pages_that_make_its_view() {
    let frame = measured_view_frame();
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(&root, frame);
    publish_padding(&host);
    let view = host
        .instance_fact_snapshot(context())
        .expect("the instance's facts")
        .records;
    let view_records = u32::try_from(view.len()).expect("a record count");
    let mut client = TestClient::connect(&host);

    let request = fact_read(&client, None, None);
    let whole = client.send(&request);
    assert_eq!(whole.state(), RuntimeReceiptState::Denied);
    assert_eq!(
        whole.outcome().code().as_str(),
        "instance_fact_snapshot_too_large_for_frame"
    );

    let pages = read_pages(&mut client, None);
    assert!(pages.len() > 1, "the view takes more than one page");
    for (index, (records, records_total, answer)) in pages.iter().enumerate() {
        assert!(!records.is_empty(), "page {index}");
        assert_eq!(*records_total, None, "page {index}");
        assert_eq!(answer.view_records, view_records, "page {index}");
        let more = index + 1 < pages.len();
        assert_eq!(
            answer.next,
            records.last().filter(|_| more).map(InstanceFactCursor::of),
            "page {index}"
        );
    }
    let read = pages
        .into_iter()
        .flat_map(|(records, _, _)| records)
        .collect::<Vec<_>>();
    assert_eq!(read, view, "the pages make the view, in its order");

    let padding = view
        .iter()
        .filter(|record| record.key.starts_with(PAD_PREFIX))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(padding.len(), PADDING);
    let pages = read_pages(&mut client, Some(PAD_PREFIX));
    assert!(pages.len() > 1, "the padding takes more than one page");
    for (index, (_, records_total, answer)) in pages.iter().enumerate() {
        assert_eq!(*records_total, Some(view_records), "page {index}");
        assert_eq!(
            usize::try_from(answer.view_records).expect("a count"),
            PADDING,
            "page {index}"
        );
    }
    let read = pages
        .into_iter()
        .flat_map(|(records, _, _)| records)
        .collect::<Vec<_>>();
    assert_eq!(read, padding, "the prefix's pages make the prefix's view");

    let last = view
        .last()
        .map(InstanceFactCursor::of)
        .expect("a last record");
    let request = fact_read(&client, None, Some(InstanceFactPage { after: Some(last) }));
    let (records, _, answer) = paged(&client.send(&request));
    assert!(records.is_empty(), "{records:?}");
    assert_eq!(
        answer,
        InstanceFactPageAnswer {
            view_records,
            next: None,
        }
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// h2, ruling 2: the publications together pass the frame; each batch is answered within it, its
// cursor before the first event it left out, so the batches read on from each cursor answer every
// publication once and in order. At most 256 events a batch and the padding's sixteen in the
// ledger already: only the bytes cut a batch here.
#[test]
fn factp_h2_a_subscription_batch_past_the_frame_is_cut_and_every_event_comes_once() {
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(&root, EVENT_FRAME_BYTES);
    let before = head(&host);
    publish_padding(&host);
    let expected = published_after(&host, before);
    assert!(expected.len() >= PADDING, "{expected:?}");
    let mut client = TestClient::connect(&host);

    let mut after = SubscriptionCursor {
        after_sequence: before,
    };
    let mut sequences = Vec::new();
    let mut batches = 0;
    while sequences.len() < expected.len() {
        assert!(batches < MAX_READS, "{sequences:?}");
        let request = client.request(subscribe(after));
        let receipt = client.send(&request);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{:?}",
            receipt.outcome()
        );
        let Some(RuntimeResult::EventBatch { batch }) = receipt.result() else {
            panic!("an event batch, got {:?}", receipt.result());
        };
        assert!(!batch.timed_out(), "batch {batches}");
        assert!(
            batch
                .events()
                .iter()
                .all(|event| event.sequence <= batch.next_cursor().after_sequence),
            "batch {batches}"
        );
        sequences.extend(batch.events().iter().map(|event| event.sequence));
        after = batch.next_cursor();
        batches += 1;
    }
    assert_eq!(
        sequences, expected,
        "every publication once, in the ledger's order"
    );
    assert!(batches > 1, "the publications took one batch");
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// h3, ruling 3: an event page of the publications with their payloads passes the frame. It is
// answered Denied with the new code, the page's bytes and the frame's, and no result; the
// connection is not ended: the next read on it is answered.
#[test]
fn factp_h3_a_read_past_the_frame_is_refused_with_its_code_and_the_connection_goes_on() {
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(&root, EVENT_FRAME_BYTES);
    publish_padding(&host);
    let mut client = TestClient::connect(&host);

    let request = client.request(RuntimeOperation::QueryEvents {
        query: published(),
        profile: ProjectionProfile::Forensic,
        page: RuntimeEventQueryPageRequest::new(256, None).expect("a page request"),
    });
    let refused = client.send(&request);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        refused.outcome().code().as_str(),
        "runtime_read_too_large_for_frame"
    );
    assert!(refused.result().is_none(), "{refused:?}");
    let actual = refused
        .outcome()
        .value("actual_bytes")
        .and_then(serde_json::Value::as_u64)
        .expect("the answer's bytes");
    assert!(
        usize::try_from(actual).expect("a size") > EVENT_FRAME_BYTES,
        "{actual}"
    );
    assert_eq!(
        refused.outcome().value("limit_bytes"),
        Some(&serde_json::json!(EVENT_FRAME_BYTES))
    );
    assert_eq!(
        refused.outcome().value("operation"),
        Some(&serde_json::json!("serve_runtime_connection"))
    );

    let request = client.request(RuntimeOperation::QueryEvents {
        query: published(),
        profile: ProjectionProfile::Concise,
        page: RuntimeEventQueryPageRequest::new(1, None).expect("a page request"),
    });
    let answered = client.send(&request);
    assert_eq!(answered.state(), RuntimeReceiptState::Completed);
    assert!(
        matches!(answered.result(), Some(RuntimeResult::EventPage { .. })),
        "{answered:?}"
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// h4, fix round 1 (ruling 3): one publication whose event alone passes the frame. The subscription
// reads on from before it; the batch that reaches it is Denied with the new code, naming that
// event's sequence, with no result; the connection is not ended: the next read on it is answered.
#[test]
fn factp_h4_an_event_alone_past_the_frame_is_refused_with_its_sequence() {
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(&root, EVENT_FRAME_BYTES);
    let before = head(&host);
    let wide = host
        .publish_fact(wide_record("inventory.factp_wide"))
        .expect("a record whose publication passes the frame");
    let sequence = host
        .query_persisted_events_for_test(published())
        .expect("the fact publications")
        .iter()
        .find(|event| *event.event_id() == wide)
        .map(PersistedEvent::sequence)
        .expect("the wide record's publication");
    let mut client = TestClient::connect(&host);

    let mut after = SubscriptionCursor {
        after_sequence: before,
    };
    let mut refused = None;
    for _ in 0..MAX_READS {
        let request = client.request(subscribe(after));
        let receipt = client.send(&request);
        if receipt.state() != RuntimeReceiptState::Completed {
            refused = Some(receipt);
            break;
        }
        let Some(RuntimeResult::EventBatch { batch }) = receipt.result() else {
            panic!("an event batch, got {:?}", receipt.result());
        };
        assert!(
            !batch.events().is_empty()
                && batch.events().iter().all(|event| event.sequence < sequence),
            "a batch before the wide record's publication: {:?}",
            batch.next_cursor()
        );
        after = batch.next_cursor();
    }
    let refused = refused.expect("the batch of the wide record's publication refused");
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        refused.outcome().code().as_str(),
        "runtime_read_too_large_for_frame"
    );
    assert!(refused.result().is_none(), "{refused:?}");
    assert_eq!(
        refused.outcome().value("ledger_sequence"),
        Some(&serde_json::json!(sequence))
    );
    assert_eq!(
        refused.outcome().value("limit_bytes"),
        Some(&serde_json::json!(EVENT_FRAME_BYTES))
    );

    let request = client.request(RuntimeOperation::QueryEvents {
        query: published(),
        profile: ProjectionProfile::Concise,
        page: RuntimeEventQueryPageRequest::new(1, None).expect("a page request"),
    });
    let answered = client.send(&request);
    assert_eq!(answered.state(), RuntimeReceiptState::Completed);
    assert!(
        matches!(answered.result(), Some(RuntimeResult::EventPage { .. })),
        "{answered:?}"
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// h5, fix round 1 (ruling 6): between the first page of the padding and the next, a record enters
// the store at a place before the first page's cursor. The pages after it do not answer it, every
// record that stayed is answered once and in the view's order, and the later pages count the view
// one record larger: each page reads the store as it is then, and a reader can tell it changed.
#[test]
fn factp_h5_a_record_that_enters_behind_the_cursor_is_not_seen_and_none_that_stayed_is_lost() {
    let frame = measured_view_frame();
    let root = TempDir::new().expect("tempdir");
    let host = framed_host(&root, frame);
    publish_padding(&host);
    let stayed = host
        .instance_fact_snapshot(context())
        .expect("the instance's facts")
        .records
        .into_iter()
        .filter(|record| record.key.starts_with(PAD_PREFIX))
        .collect::<Vec<_>>();
    let mut client = TestClient::connect(&host);

    let request = fact_read(&client, Some(PAD_PREFIX), Some(InstanceFactPage::default()));
    let (first, _, first_page) = paged(&client.send(&request));
    let cursor = first_page.next.clone().expect("a page after the first");
    let behind = format!("{}_late", first[0].key);
    assert!(
        behind < cursor.key,
        "{behind} comes before the cursor {}",
        cursor.key
    );
    host.publish_fact(stored_fact(
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        &behind,
        ContractFactValue::String("y".repeat(900)),
        "snapshot:factp-late",
        Vec::new(),
    ))
    .expect("a record behind the cursor");

    let later = read_pages_after(&mut client, Some(PAD_PREFIX), Some(cursor));
    for (index, (_, _, answer)) in later.iter().enumerate() {
        assert_eq!(
            answer.view_records,
            first_page.view_records + 1,
            "page {} counts the record that entered",
            index + 1
        );
    }
    let read = first
        .into_iter()
        .chain(later.into_iter().flat_map(|(records, _, _)| records))
        .collect::<Vec<_>>();
    assert!(
        read.iter().all(|record| record.key != behind),
        "the record behind the cursor is not answered"
    );
    assert_eq!(
        read, stayed,
        "every record that stayed, once, in the view's order"
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
