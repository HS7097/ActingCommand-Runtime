// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B1 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
// `contracts/instance-fact-store.md`, "Resource book facts"): an instance's resource book
// `session.book`, the record only the Runtime writes, through the host:
//
// - the Runtime's write reads the record, changes one row and publishes the whole book, and a
//   second write in the same millisecond is taken;
// - a stored record the format cannot read (a member missing, a member of another type,
//   another version, two rows of one key) is no book: the next write replaces it whole and records
//   one `resource_book_record_unreadable`, and the host goes on;
// - a client's publication of the key, and the Runtime's ordinary path, are refused
//   `resource_book_key_reserved` with nothing appended, while another `session.` key publishes;
// - the evaluation's facts and their identity are the same with the record and without it;
// - a restart loads the record back from the ledger unchanged.
//
// This slice has no writer outside tests: the write is reached through the host's test entry, and a
// record of another writer through the book's own publication purpose. Every expected value is the
// contract's. The keys, runs and events are made up; times are on a manual Runtime clock and nothing
// sleeps.

use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, RESOURCE_BOOK_FACT_KEY, ResourceBook, ResourceBookEndReason, ResourceBookProblem,
    ResourceBookRow, ResourceBookRowEnd, ResourceBookState, RuntimePayload,
};
use serde_json::json;

const KEY_RESERVED: &str = "resource_book_key_reserved";
const UNREADABLE: &str = "resource_book_record_unreadable";
const KEY_A: &str = "resource.neutral_a";
const KEY_B: &str = "inventory.neutral_b";
const KEY_C: &str = "resource.neutral_c";
const NOTE_KEY: &str = "session.neutral.note";
const SECOND_MS: u64 = 1_000;
const HOUR_MS: u64 = 3_600_000;
// When every base reading of these tests was observed: a minute before the fixture's time.
const BASE_OBSERVED_MS: u64 = POLICY_NOW_UNIX_MS - 60_000;

/// One host on `root` and its pieces, which a restart reuses.
struct Bench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    instance: InstanceId,
}

impl Bench {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            clock: Arc::new(ManualRuntimeClock::new(
                POLICY_NOW_UNIX_MS,
                POLICY_NOW_UNIX_MS,
            )),
            instance: instance_id(),
        }
    }

    /// A host of the policy instance on the manual clock.
    fn start(&self) -> RuntimeHost {
        RuntimeHost::start(
            config(&self.root).with_runtime_clock(self.clock.clone()),
            Arc::new(FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                self.instance,
                Arc::new(FakeState::default()),
            )),
        )
        .expect("the runtime host")
    }

    /// Moves the Runtime clock to `at`, which it answers.
    fn at(&self, at: u64) -> u64 {
        advance_manual_clock_to(&self.clock, at);
        at
    }
}

// A row in force on the reading of `base_event`, which read `base_value`: `runs` runs booked
// `gains` and `losses` on it, the first `run-1` and the latest `run-<runs>`, the latest at `as_of`.
fn booked(
    base_event: &str,
    base_value: i64,
    gains: i64,
    losses: i64,
    runs: u32,
    as_of: u64,
) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: base_event.to_owned(),
        base_value,
        base_observed_at_unix_ms: BASE_OBSERVED_MS,
        regenerated: 0,
        gains,
        losses,
        value: base_value + gains - losses,
        runs,
        first_run: (runs > 0).then(|| "run-1".to_owned()),
        last_run: (runs > 0).then(|| format!("run-{runs}")),
        as_of_unix_ms: as_of,
        end: None,
    }
}

// A row held back on the reading of `base_event`, which read `base_value`, by a run that booked
// nothing on it, at `as_of`.
fn held(base_event: &str, base_value: i64, as_of: u64) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::Held,
        base_event: base_event.to_owned(),
        base_value,
        base_observed_at_unix_ms: BASE_OBSERVED_MS,
        regenerated: 0,
        gains: 0,
        losses: 0,
        value: base_value,
        runs: 0,
        first_run: None,
        last_run: None,
        as_of_unix_ms: as_of,
        end: Some(ResourceBookRowEnd {
            reason: ResourceBookEndReason::RunUnbooked,
            by: Some("run-unbooked".to_owned()),
        }),
    }
}

// A row ended after one booked run, when that run would have booked past its declared runs.
fn ended(as_of: u64) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::Ended,
        base_event: "event-c".to_owned(),
        base_value: 40,
        base_observed_at_unix_ms: BASE_OBSERVED_MS,
        regenerated: 0,
        gains: 10,
        losses: 0,
        value: 50,
        runs: 1,
        first_run: Some("run-1".to_owned()),
        last_run: Some("run-1".to_owned()),
        as_of_unix_ms: as_of,
        end: Some(ResourceBookRowEnd {
            reason: ResourceBookEndReason::MaxRuns,
            by: Some("run-2".to_owned()),
        }),
    }
}

// The book of `rows`, each one the format holds.
fn expected(rows: &[(&str, ResourceBookRow)]) -> ResourceBook {
    let mut book = ResourceBook::default();
    for (fact_key, row) in rows {
        book.set_row(fact_key, row.clone())
            .expect("a row the format holds");
    }
    book
}

// The Runtime's write of the policy instance's book from the run `subject`, setting `rows`.
fn write(host: &RuntimeHost, subject: &str, rows: &[(&str, ResourceBookRow)]) {
    host.write_resource_book_rows_for_test(
        POLICY_INSTANCE_ALIAS,
        subject,
        rows.iter()
            .map(|&(fact_key, ref row)| (fact_key.to_owned(), row.clone()))
            .collect(),
    )
    .expect("the Runtime's write of the book");
}

// The policy instance's book as the store holds it, which must be one the format reads.
fn book(host: &RuntimeHost) -> ResourceBook {
    match host
        .resource_book_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the stored book")
    {
        Some(Ok(book)) => book,
        other => panic!("a book the format reads, got {other:?}"),
    }
}

fn context() -> InstanceFactContext {
    InstanceFactContext {
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        server_id: "fixture-server-a".to_owned(),
        game_id: "fixture-game-a".to_owned(),
    }
}

// The book's record as the instance's fact read answers it.
fn book_record(host: &RuntimeHost) -> FactRecord {
    host.instance_fact_snapshot(context())
        .expect("the instance's facts")
        .records
        .into_iter()
        .find(|record| record.key == RESOURCE_BOOK_FACT_KEY)
        .expect("the book's record")
}

// The `fact.published` records in the ledger, and those of them that carry the book's key.
fn publications(host: &RuntimeHost) -> (usize, usize) {
    let published = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::FactPublished),
            ..EventQuery::default()
        })
        .expect("the published facts");
    let of_book = published
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => payload
                .records()
                .any(|record| record.key == RESOURCE_BOOK_FACT_KEY),
            _ => false,
        })
        .count();
    (published.len(), of_book)
}

// The warnings of `code`, in ledger order.
fn warnings(host: &RuntimeHost, code: &str) -> Vec<Outcome> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("the runtime failures")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(failed))
            if failed.outcome().code().as_str() == code =>
        {
            Some(failed.outcome().clone())
        }
        _ => None,
    })
    .collect()
}

// An ordinary `session.` fact of the policy instance, observed at `at`, without expiry.
fn note(at: u64, snapshot: &str) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        key: NOTE_KEY.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::String("neutral".to_owned()),
        },
        observed_at_unix_ms: at,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "detector.fixture".to_owned(),
        source_snapshot_id: snapshot.to_owned(),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

// The Runtime's write reads the instance's record (none at first), changes the rows it is given
// and publishes the whole book in one record of the instance: `session.book`, from the detector
// `runtime.resource-book` and the snapshot `resource_book:booked:<run>`, full confidence, no
// expiry, no `invalidate_on`, observed at the Runtime clock, its value the format's record of the
// book. A second write in the same millisecond changes one row, keeps the other, and is observed
// one millisecond after the first.
#[test]
fn book_b1_t1_the_runtime_writes_the_whole_book_and_changes_one_row() {
    let bench = Bench::new();
    let host = bench.start();
    assert_eq!(
        host.resource_book_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the stored book"),
        None,
        "no instance holds a book before a write"
    );
    let at = bench.at(POLICY_NOW_UNIX_MS + HOUR_MS);
    let first = [
        (KEY_A, booked("event-a", 100, 5, 30, 2, at)),
        (KEY_B, held("event-b", 7, at)),
    ];
    write(&host, "run-2", &first);
    assert_eq!(book(&host), expected(&first));
    let record = book_record(&host);
    assert_eq!(
        record.scope,
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        }
    );
    assert_eq!(record.source_detector, "runtime.resource-book");
    assert_eq!(record.source_snapshot_id, "resource_book:booked:run-2");
    assert_eq!(record.schema_version, "fact.v1");
    assert_eq!(record.confidence_milli, 1_000);
    assert_eq!(record.expires_at_unix_ms, None);
    assert!(record.invalidate_on.is_empty());
    assert_eq!(record.observed_at_unix_ms, at);
    assert_eq!(
        record.content,
        FactContent::Inline {
            value: expected(&first).value(POLICY_INSTANCE_ALIAS),
        }
    );

    let second = [(KEY_A, booked("event-a", 100, 5, 60, 3, at))];
    write(&host, "run-3", &second);
    assert_eq!(
        book(&host),
        expected(&[
            (KEY_A, booked("event-a", 100, 5, 60, 3, at)),
            (KEY_B, held("event-b", 7, at)),
        ]),
        "the second write changed one row and kept the other"
    );
    let record = book_record(&host);
    assert_eq!(record.source_snapshot_id, "resource_book:booked:run-3");
    assert_eq!(record.observed_at_unix_ms, at + 1);
    assert_eq!(publications(&host).1, 2, "one record per write");
    assert!(warnings(&host, UNREADABLE).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// A stored record the format cannot read whole, as another writer could leave it, is no
// book: the read says why, and the next write takes no row of it, replaces it whole with the book it
// writes and records one Warning `resource_book_record_unreadable` with the instance, the problem
// and what it names, and nothing that is an amount. The host goes on: it is not latched, the
// evaluation's facts are still projected, and the next case writes again. The four cases: a member
// missing, a member of another type, another version, two rows of one key.
#[test]
fn book_b1_t2_an_unreadable_record_is_no_book_and_the_next_write_replaces_it() {
    let bench = Bench::new();
    let host = bench.start();
    host.activate_policy_catalog(&policy_sources(1))
        .expect("the fixture catalog");
    let mut at = bench.at(POLICY_NOW_UNIX_MS + HOUR_MS);
    let rows = match expected(&[(KEY_A, booked("event-a", 100, 5, 30, 2, at))])
        .value(POLICY_INSTANCE_ALIAS)
    {
        ContractFactValue::RecordList(rows) => rows,
        other => panic!("a record list, got {other:?}"),
    };
    let (header, row) = (rows[0].clone(), rows[1].clone());
    let mut missing = row.clone();
    missing.remove("base_event");
    let mut wrong_type = row.clone();
    wrong_type.insert("gains".to_owned(), FactScalar::String("5".to_owned()));
    let mut later = header.clone();
    later.insert(
        "schema_version".to_owned(),
        FactScalar::String("actingcommand.resource-book.v3".to_owned()),
    );
    let cases = [
        (
            "a member missing",
            vec![header.clone(), missing],
            ResourceBookProblem::MemberMissing,
            Some("base_event"),
            Some(KEY_A),
            None,
        ),
        (
            "a member of another type",
            vec![header.clone(), wrong_type],
            ResourceBookProblem::MemberTypeWrong,
            Some("gains"),
            Some(KEY_A),
            None,
        ),
        (
            "another version",
            vec![later, row.clone()],
            ResourceBookProblem::VersionUnknown,
            None,
            None,
            Some("actingcommand.resource-book.v3"),
        ),
        (
            "two rows of one key",
            vec![header.clone(), row.clone(), row.clone()],
            ResourceBookProblem::KeyDuplicate,
            None,
            Some(KEY_A),
            None,
        ),
    ];
    for (index, (case, stored, problem, member, fact_key, schema_version)) in
        cases.into_iter().enumerate()
    {
        at = bench.at(at + SECOND_MS);
        host.publish_resource_book_value_for_test(
            POLICY_INSTANCE_ALIAS,
            ContractFactValue::RecordList(stored),
            &format!("stored-{index}"),
        )
        .expect("a record another writer made");
        match host
            .resource_book_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the stored book")
        {
            Some(Err(defect)) => assert_eq!(defect.problem, problem, "{case}"),
            other => panic!("{case}: an unreadable record, got {other:?}"),
        }

        let before = warnings(&host, UNREADABLE).len();
        at = bench.at(at + SECOND_MS);
        let written = [(KEY_B, held("event-b", 7, at))];
        write(&host, &format!("run-{index}"), &written);
        let found = warnings(&host, UNREADABLE);
        assert_eq!(found.len(), before + 1, "{case}: one warning");
        let warning = found.last().expect("the warning");
        assert_eq!(
            warning.value("alias"),
            Some(&json!(POLICY_INSTANCE_ALIAS)),
            "{case}"
        );
        assert_eq!(
            warning.value("resource_book_problem"),
            Some(&json!(problem.as_str())),
            "{case}"
        );
        assert_eq!(
            warning.value("member"),
            member.map(|member| json!(member)).as_ref(),
            "{case}"
        );
        assert_eq!(
            warning.value("fact_key"),
            fact_key.map(|fact_key| json!(fact_key)).as_ref(),
            "{case}"
        );
        assert_eq!(
            warning.value("schema_version"),
            schema_version
                .map(|schema_version| json!(schema_version))
                .as_ref(),
            "{case}"
        );
        assert_eq!(
            book(&host),
            expected(&written),
            "{case}: the write replaced the record whole"
        );
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{case}"
        );
        host.projected_policy_facts_for_test()
            .expect("the evaluation's facts are projected");
    }
    host.close().expect("close the host");
}

// Only the Runtime writes the key: an agent's PublishFact of `session.book`, a PublishFacts that
// holds it beside an ordinary key, and the Runtime's own ordinary publication path are refused
// `resource_book_key_reserved` with the key, as a request's error, not fatal, and nothing is
// appended. Another `session.` key publishes as before.
#[test]
fn book_b1_t3_only_the_runtime_writes_the_key() {
    let bench = Bench::new();
    let host = bench.start();
    let scope = FactScope::Instance {
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
    };
    let book_fact = stored_fact(
        scope.clone(),
        RESOURCE_BOOK_FACT_KEY,
        ContractFactValue::RecordList(Vec::new()),
        "snapshot:book-b1-client",
        Vec::new(),
    );
    let note_fact = stored_fact(
        scope.clone(),
        NOTE_KEY,
        ContractFactValue::String("neutral".to_owned()),
        "snapshot:book-b1-client",
        Vec::new(),
    );
    let mut client = TestClient::connect(&host);
    let before = publications(&host);
    let refused = [
        client.agent_request(RuntimeOperation::PublishFact {
            record: book_fact.clone(),
        }),
        client.agent_request(RuntimeOperation::PublishFacts {
            observation: actingcommand_contract::FactObservation {
                records: vec![note_fact.clone(), book_fact.clone()],
            },
        }),
    ];
    for request in &refused {
        let receipt = client.send(request);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(
            receipt.outcome().code().as_str(),
            KEY_RESERVED,
            "{receipt:?}"
        );
        assert_eq!(
            receipt.outcome().value("fact_key"),
            Some(&json!(RESOURCE_BOOK_FACT_KEY)),
            "{receipt:?}"
        );
    }
    let error = host
        .publish_fact(book_fact)
        .expect_err("only the Runtime's write of the book publishes the key");
    assert_eq!(error.code(), KEY_RESERVED, "{error:?}");
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(publications(&host), before, "nothing is appended");
    assert_eq!(
        host.resource_book_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the stored book"),
        None
    );

    let ordinary = client.agent_request(RuntimeOperation::PublishFact { record: note_fact });
    let receipt = client.send(&ordinary);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(publications(&host).0, before.0 + 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}

// The scheduler's projection leaves the book out: after the Runtime's write, the evaluation's facts,
// its instances, task states and outcomes, and its `fact_snapshot_id`, are those before it; only the
// ledger position moved. An ordinary `session.` fact published next is in the projection and moves
// its identity, so the projection read the store.
#[test]
fn book_b1_t4_the_projection_is_the_same_with_the_book_and_without_it() {
    let bench = Bench::new();
    let host = bench.start();
    host.activate_policy_catalog(&policy_sources(1))
        .expect("the fixture catalog");
    let at = bench.at(POLICY_NOW_UNIX_MS + HOUR_MS);
    let without = host
        .projected_policy_facts_for_test()
        .expect("the evaluation's facts without the book");

    write(
        &host,
        "run-4",
        &[
            (KEY_A, booked("event-a", 100, 5, 30, 2, at)),
            (KEY_B, held("event-b", 7, at)),
        ],
    );
    assert_eq!(publications(&host).1, 1, "the book is in the ledger");
    let mut with = host
        .projected_policy_facts_for_test()
        .expect("the evaluation's facts with the book");
    assert!(
        with.facts
            .iter()
            .all(|fact| fact.fact_key != RESOURCE_BOOK_FACT_KEY),
        "{:?}",
        with.facts
    );
    with.ledger_position = without.ledger_position;
    assert_eq!(
        with, without,
        "the same facts and identity with the book and without it"
    );

    host.publish_fact(note(at, "snapshot:book-b1-note"))
        .expect("an ordinary session. fact");
    let noted = host
        .projected_policy_facts_for_test()
        .expect("the evaluation's facts with the note");
    assert!(
        noted.facts.iter().any(|fact| fact.fact_key == NOTE_KEY),
        "{:?}",
        noted.facts
    );
    assert_ne!(noted.fact_snapshot_id, without.fact_snapshot_id);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// The book is an ordinary tagged record of the ledger: a restart loads it back as it was written,
// its held and ended rows, and the start writes no record of the key. Workflow #522 BOOK-B2: a
// row in force is ended by the start (`restart`), which its own gate shows; this book holds none.
#[test]
fn book_b1_t5_a_restart_loads_the_book_back_unchanged() {
    let bench = Bench::new();
    let host = bench.start();
    let at = bench.at(POLICY_NOW_UNIX_MS + HOUR_MS);
    let rows = [(KEY_B, held("event-b", 7, at)), (KEY_C, ended(at))];
    write(&host, "run-5", &rows);
    let written = book_record(&host);
    host.close().expect("close the first host");

    bench.at(at + HOUR_MS);
    let restarted = bench.start();
    assert!(
        restarted
            .fatal_error()
            .expect("read the fatal state")
            .is_none()
    );
    assert_eq!(book(&restarted), expected(&rows));
    assert_eq!(
        book_record(&restarted),
        written,
        "the record the ledger holds, unchanged"
    );
    assert_eq!(
        publications(&restarted).1,
        1,
        "the start wrote no record of the key"
    );
    restarted.close().expect("close the restarted host");
}
