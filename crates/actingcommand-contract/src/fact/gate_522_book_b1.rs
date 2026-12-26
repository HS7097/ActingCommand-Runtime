// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B1 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
// `contracts/instance-fact-store.md`, "Resource book facts"): the format of an instance's resource
// book `session.book`, version 2 since Workflow #522 BOOK-B4b-1. A book written as its record reads
// back as the same book, through the ledger's JSON too, every member named as the contract names
// it; a record a reader cannot read whole (a member missing, a member of another type, another version,
// two rows of one key, and the other problems) is unreadable as a whole and says why; and a row
// the format does not hold is never written. Every expected value is the contract's. The keys,
// runs and events are made up.

use super::*;

const INSTANCE: &str = "instance-a";
const KEY_A: &str = "resource.example_a";
const KEY_B: &str = "inventory.example_b";
const KEY_C: &str = "resource.example_c";

// A row in force: it booked two runs on its base, a gain and a loss.
fn in_force() -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: "event-base-a".to_owned(),
        base_value: 120,
        base_observed_at_unix_ms: 1_000,
        regenerated: 0,
        gains: 5,
        losses: 30,
        value: 95,
        runs: 2,
        first_run: Some("run-first".to_owned()),
        last_run: Some("run-latest".to_owned()),
        as_of_unix_ms: 2_000,
        end: None,
    }
}

// A row held back on its base after a drift, with no run booked and nothing named that did it.
fn held() -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::Held,
        base_event: "event-base-b".to_owned(),
        base_value: 7,
        base_observed_at_unix_ms: 1_500,
        regenerated: 0,
        gains: 0,
        losses: 0,
        value: 7,
        runs: 0,
        first_run: None,
        last_run: None,
        as_of_unix_ms: 3_000,
        end: Some(ResourceBookRowEnd {
            reason: ResourceBookEndReason::Drift,
            by: None,
        }),
    }
}

// A row ended after one booked run by a run that booked nothing on it.
fn ended() -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::Ended,
        base_event: "event-base-c".to_owned(),
        base_value: 40,
        base_observed_at_unix_ms: 1_700,
        regenerated: 0,
        gains: 10,
        losses: 0,
        value: 50,
        runs: 1,
        first_run: Some("run-only".to_owned()),
        last_run: Some("run-only".to_owned()),
        as_of_unix_ms: 4_000,
        end: Some(ResourceBookRowEnd {
            reason: ResourceBookEndReason::RunUnbooked,
            by: Some("run-unbooked".to_owned()),
        }),
    }
}

fn book() -> ResourceBook {
    let mut book = ResourceBook::default();
    for (fact_key, row) in [(KEY_A, in_force()), (KEY_B, held()), (KEY_C, ended())] {
        book.set_row(fact_key, row).expect("a row the format holds");
    }
    book
}

fn rows_of(value: &FactValue) -> Vec<BTreeMap<String, FactScalar>> {
    match value {
        FactValue::RecordList(rows) => rows.clone(),
        other => panic!("a record list, got {other:?}"),
    }
}

fn text(value: &str) -> FactScalar {
    FactScalar::String(value.to_owned())
}

// The record of `rows` (a header and the book's key rows) holding the header and the row of
// `KEY_A` alone, that row as `change` leaves it.
fn changed(
    rows: &[BTreeMap<String, FactScalar>],
    change: impl FnOnce(&mut BTreeMap<String, FactScalar>),
) -> FactValue {
    let mut row = rows[2].clone();
    change(&mut row);
    FactValue::RecordList(vec![rows[0].clone(), row])
}

fn defect(
    problem: ResourceBookProblem,
    member: Option<&str>,
    fact_key: Option<&str>,
) -> ResourceBookDefect {
    ResourceBookDefect {
        problem,
        member: member.map(str::to_owned),
        fact_key: fact_key.map(str::to_owned),
        schema_version: None,
    }
}

// The record of a book is a header row, then one row per key in key order, each member named and
// typed as the contract writes it; it reads back as the same book, from the value and from its
// stored content, also after the ledger's JSON; it is a valid fact of the key. Every state's and
// every end reason's word reads back as itself, and a write's snapshot id is
// `resource_book:<write>:<subject>`.
#[test]
fn book_b1_c1_a_book_round_trips_through_its_record_list() {
    let book = book();
    assert_eq!(book.len(), 3);
    let value = book.value(INSTANCE);
    let rows = rows_of(&value);
    assert_eq!(rows.len(), 4, "a header and three key rows");
    assert_eq!(
        rows[0],
        BTreeMap::from([
            ("row".to_owned(), text("header")),
            (
                "schema_version".to_owned(),
                text("actingcommand.resource-book.v2")
            ),
            ("instance".to_owned(), text(INSTANCE)),
        ])
    );
    assert_eq!(
        RESOURCE_BOOK_SCHEMA_VERSION,
        "actingcommand.resource-book.v2"
    );
    assert_eq!(
        rows[1..]
            .iter()
            .map(|row| row["fact_key"].clone())
            .collect::<Vec<_>>(),
        vec![text(KEY_B), text(KEY_A), text(KEY_C)],
        "key rows in key order"
    );
    assert_eq!(
        rows[2],
        BTreeMap::from([
            ("row".to_owned(), text("key")),
            ("fact_key".to_owned(), text(KEY_A)),
            ("state".to_owned(), text("in_force")),
            ("base_event".to_owned(), text("event-base-a")),
            ("base_value".to_owned(), FactScalar::Integer(120)),
            (
                "base_observed_at".to_owned(),
                FactScalar::TimestampMs(1_000)
            ),
            ("regenerated".to_owned(), FactScalar::Integer(0)),
            ("gains".to_owned(), FactScalar::Integer(5)),
            ("losses".to_owned(), FactScalar::Integer(30)),
            ("value".to_owned(), FactScalar::Integer(95)),
            ("runs".to_owned(), FactScalar::Integer(2)),
            ("first_run".to_owned(), text("run-first")),
            ("last_run".to_owned(), text("run-latest")),
            ("as_of".to_owned(), FactScalar::TimestampMs(2_000)),
        ])
    );
    let held_row = &rows[1];
    assert_eq!(held_row["state"], text("held"));
    assert_eq!(held_row["end_reason"], text("drift"));
    assert!(!held_row.contains_key("end_by"));
    assert!(!held_row.contains_key("first_run"));
    assert!(!held_row.contains_key("last_run"));
    let ended_row = &rows[3];
    assert_eq!(ended_row["state"], text("ended"));
    assert_eq!(ended_row["end_reason"], text("run_unbooked"));
    assert_eq!(ended_row["end_by"], text("run-unbooked"));

    assert_eq!(ResourceBook::read(&value, INSTANCE), Ok(book.clone()));
    let content = FactContent::Inline {
        value: value.clone(),
    };
    assert_eq!(
        ResourceBook::read_content(&content, INSTANCE),
        Ok(book.clone())
    );
    let stored: FactValue =
        serde_json::from_value(serde_json::to_value(&value).expect("the value's JSON"))
            .expect("the value from its JSON");
    assert_eq!(ResourceBook::read(&stored, INSTANCE), Ok(book.clone()));
    assert_eq!(
        ResourceBook::read(&ResourceBook::default().value(INSTANCE), INSTANCE),
        Ok(ResourceBook::default()),
        "a book of no key is its header alone"
    );

    let record = FactRecord {
        scope: FactScope::Instance {
            instance_id: INSTANCE.to_owned(),
        },
        key: RESOURCE_BOOK_FACT_KEY.to_owned(),
        content,
        observed_at_unix_ms: 5_000,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: RESOURCE_BOOK_DETECTOR.to_owned(),
        source_snapshot_id: resource_book_snapshot_id(ResourceBookWrite::Booked, "run-latest"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "b".repeat(64),
        invalidate_on: Vec::new(),
    };
    record
        .validate()
        .expect("the book's record is a valid fact");
    assert_eq!(RESOURCE_BOOK_FACT_KEY, "session.book");
    assert_eq!(record.source_snapshot_id, "resource_book:booked:run-latest");
    assert_eq!(
        resource_book_snapshot_id(
            ResourceBookWrite::Stopped(ResourceBookEndReason::Drift),
            "event-reading"
        ),
        "resource_book:drift:event-reading"
    );

    for state in ResourceBookState::ALL {
        assert_eq!(ResourceBookState::from_word(state.as_str()), Some(state));
    }
    for reason in ResourceBookEndReason::ALL {
        assert_eq!(
            ResourceBookEndReason::from_word(reason.as_str()),
            Some(reason)
        );
    }
    assert_eq!(
        ResourceBookEndReason::ALL.map(ResourceBookEndReason::as_str),
        [
            "run_unbooked",
            "underflow",
            "max_runs",
            "drift",
            "takeover",
            "outside_input",
            "restart",
            "turns_uncounted"
        ]
    );
}

// A record a reader cannot read whole is unreadable as a whole, no row taken, and says
// why: a member missing, a member of another type, another version, two rows of one key; and a
// member it does not know, no header, another instance's header, members that contradict each
// other, an unknown state word, a row that is no key row, a value that is no record list.
#[test]
fn book_b1_c2_a_record_it_cannot_read_whole_is_unreadable_and_names_why() {
    let rows = rows_of(&book().value(INSTANCE));
    let header = rows[0].clone();
    let row_a = rows[2].clone();
    assert_eq!(row_a["fact_key"], text(KEY_A));

    let missing = changed(&rows, |row| {
        row.remove("base_event");
    });
    assert_eq!(
        ResourceBook::read(&missing, INSTANCE),
        Err(defect(
            ResourceBookProblem::MemberMissing,
            Some("base_event"),
            Some(KEY_A)
        ))
    );
    let wrong_type = changed(&rows, |row| {
        row.insert("gains".to_owned(), text("5"));
    });
    assert_eq!(
        ResourceBook::read(&wrong_type, INSTANCE),
        Err(defect(
            ResourceBookProblem::MemberTypeWrong,
            Some("gains"),
            Some(KEY_A)
        ))
    );
    let mut later = header.clone();
    later.insert(
        "schema_version".to_owned(),
        text("actingcommand.resource-book.v3"),
    );
    later.insert("note".to_owned(), text("a later version's member"));
    assert_eq!(
        ResourceBook::read(&FactValue::RecordList(vec![later, row_a.clone()]), INSTANCE),
        Err(ResourceBookDefect {
            problem: ResourceBookProblem::VersionUnknown,
            member: None,
            fact_key: None,
            schema_version: Some("actingcommand.resource-book.v3".to_owned()),
        })
    );
    assert_eq!(
        ResourceBook::read(
            &FactValue::RecordList(vec![header.clone(), row_a.clone(), row_a.clone()]),
            INSTANCE
        ),
        Err(defect(ResourceBookProblem::KeyDuplicate, None, Some(KEY_A)))
    );

    let unknown = changed(&rows, |row| {
        row.insert("note".to_owned(), text("a member of no row"));
    });
    assert_eq!(
        ResourceBook::read(&unknown, INSTANCE),
        Err(defect(
            ResourceBookProblem::MemberUnknown,
            Some("note"),
            Some(KEY_A)
        ))
    );
    assert_eq!(
        ResourceBook::read(&FactValue::RecordList(vec![row_a.clone()]), INSTANCE),
        Err(defect(ResourceBookProblem::HeaderMissing, None, None))
    );
    assert_eq!(
        ResourceBook::read(&FactValue::RecordList(Vec::new()), INSTANCE),
        Err(defect(ResourceBookProblem::HeaderMissing, None, None))
    );
    assert_eq!(
        ResourceBook::read(&book().value(INSTANCE), "instance-b"),
        Err(defect(
            ResourceBookProblem::InstanceMismatch,
            Some("instance"),
            None
        ))
    );
    let off_by_one = changed(&rows, |row| {
        row.insert("value".to_owned(), FactScalar::Integer(96));
    });
    assert_eq!(
        ResourceBook::read(&off_by_one, INSTANCE),
        Err(defect(
            ResourceBookProblem::RowInconsistent,
            Some("value"),
            Some(KEY_A)
        ))
    );
    let unknown_state = changed(&rows, |row| {
        row.insert("state".to_owned(), text("open"));
    });
    assert_eq!(
        ResourceBook::read(&unknown_state, INSTANCE),
        Err(defect(
            ResourceBookProblem::MemberValueInvalid,
            Some("state"),
            Some(KEY_A)
        ))
    );
    let second_header = FactValue::RecordList(vec![header.clone(), header.clone()]);
    assert_eq!(
        ResourceBook::read(&second_header, INSTANCE),
        Err(defect(ResourceBookProblem::RowUnknown, None, None))
    );
    assert_eq!(
        ResourceBook::read(&FactValue::Integer(3), INSTANCE),
        Err(defect(ResourceBookProblem::NotRecordList, None, None))
    );
    assert_eq!(
        ResourceBookProblem::ALL
            .iter()
            .map(|problem| problem.as_str())
            .collect::<Vec<_>>(),
        [
            "not_record_list",
            "header_missing",
            "version_unknown",
            "instance_mismatch",
            "row_unknown",
            "member_missing",
            "member_unknown",
            "member_type_wrong",
            "member_value_invalid",
            "row_inconsistent",
            "key_duplicate",
            "keys_exceeded"
        ]
    );
}

// A row the format does not hold is never written and the book stays as it was: a key outside the
// reading keys or under `inventory.list.`, a value that is not `base_value + gains - losses`, an
// end on a row in force, a first run on a row of no run, a negative sum. A book holds 256 keys: a
// 257th is refused, a row of a key it holds is still replaced, and a record of 257 key rows is
// unreadable.
#[test]
fn book_b1_c3_a_row_the_format_does_not_hold_is_not_written() {
    let mut book = ResourceBook::default();
    for fact_key in [
        "session.example",
        "display.example",
        "inventory.list.example",
    ] {
        assert_eq!(
            book.set_row(fact_key, in_force()),
            Err(ResourceBookDefect {
                problem: ResourceBookProblem::MemberValueInvalid,
                member: Some("fact_key".to_owned()),
                fact_key: Some(fact_key.to_owned()),
                schema_version: None,
            }),
            "{fact_key}"
        );
    }
    let mut inconsistent = in_force();
    inconsistent.value += 1;
    let mut ended_in_force = in_force();
    ended_in_force.end = held().end;
    let mut run_without_runs = held();
    run_without_runs.first_run = Some("run-first".to_owned());
    let mut negative = in_force();
    negative.losses = -30;
    negative.value = 150;
    for (row, problem, member) in [
        (inconsistent, ResourceBookProblem::RowInconsistent, "value"),
        (
            ended_in_force,
            ResourceBookProblem::RowInconsistent,
            "end_reason",
        ),
        (
            run_without_runs,
            ResourceBookProblem::RowInconsistent,
            "first_run",
        ),
        (negative, ResourceBookProblem::MemberValueInvalid, "losses"),
    ] {
        assert_eq!(
            book.set_row(KEY_A, row),
            Err(defect(problem, Some(member), Some(KEY_A))),
            "{member}"
        );
    }
    assert!(book.is_empty(), "nothing was written");

    for index in 0..MAX_RESOURCE_BOOK_KEYS {
        book.set_row(&format!("resource.example_{index:03}"), held())
            .expect("a key within the bound");
    }
    assert_eq!(book.len(), 256);
    assert_eq!(
        book.set_row(KEY_B, held()),
        Err(defect(ResourceBookProblem::KeysExceeded, None, Some(KEY_B)))
    );
    book.set_row("resource.example_000", in_force())
        .expect("a key the book holds is replaced in place");
    assert_eq!(book.len(), 256);
    assert_eq!(book.row("resource.example_000"), Some(&in_force()));
    assert_eq!(
        ResourceBook::read(&book.value(INSTANCE), INSTANCE),
        Ok(book.clone())
    );

    let mut rows = rows_of(&book.value(INSTANCE));
    let mut extra = rows[1].clone();
    extra.insert("fact_key".to_owned(), text(KEY_B));
    rows.push(extra);
    assert_eq!(
        ResourceBook::read(&FactValue::RecordList(rows), INSTANCE),
        Err(defect(ResourceBookProblem::KeysExceeded, None, Some(KEY_B)))
    );
}
