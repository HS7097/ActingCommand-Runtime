// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b;
// `contracts/instance-fact-store.md`, "Resource book facts"): version 2 of the record of an instance's
// resource book. A row holds what its key regenerated since the reading it rests on (`regenerated`)
// and may end `turns_uncounted`; a record of version 1, written here member by member as version 1
// names them, is read as rows that booked none, and is version 2 once it is written again. Every
// expected value is the contract's. The keys, runs and events are made up.

use super::*;

const INSTANCE: &str = "instance-a";
const KEY: &str = "resource.example_a";
const VERSION_1: &str = "actingcommand.resource-book.v1";

fn text(value: &str) -> FactScalar {
    FactScalar::String(value.to_owned())
}

// A row in force of one run on a reading of 100: 12 regenerated, 5 gained and 30 lost since.
fn row() -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: "event-base".to_owned(),
        base_value: 100,
        base_observed_at_unix_ms: 1_000,
        regenerated: 12,
        gains: 5,
        losses: 30,
        value: 87,
        runs: 1,
        first_run: Some("run-1".to_owned()),
        last_run: Some("run-1".to_owned()),
        as_of_unix_ms: 2_000,
        end: None,
    }
}

fn book_of(row: ResourceBookRow) -> ResourceBook {
    let mut book = ResourceBook::default();
    book.set_row(KEY, row).expect("a row the format holds");
    book
}

fn rows_of(value: &FactValue) -> Vec<BTreeMap<String, FactScalar>> {
    match value {
        FactValue::RecordList(rows) => rows.clone(),
        other => panic!("a record list, got {other:?}"),
    }
}

// A record of `version` holding one key row of `members`.
fn record(version: &str, members: BTreeMap<String, FactScalar>) -> FactValue {
    FactValue::RecordList(vec![
        BTreeMap::from([
            ("row".to_owned(), text("header")),
            ("schema_version".to_owned(), text(version)),
            ("instance".to_owned(), text(INSTANCE)),
        ]),
        members,
    ])
}

// A key row as version 1 wrote it: a row in force of one run that lost 30 of the 100 it read.
fn version_1_row() -> BTreeMap<String, FactScalar> {
    BTreeMap::from(
        [
            ("row", text("key")),
            ("fact_key", text(KEY)),
            ("state", text("in_force")),
            ("base_event", text("event-base")),
            ("base_value", FactScalar::Integer(100)),
            ("base_observed_at", FactScalar::TimestampMs(1_000)),
            ("gains", FactScalar::Integer(0)),
            ("losses", FactScalar::Integer(30)),
            ("value", FactScalar::Integer(70)),
            ("runs", FactScalar::Integer(1)),
            ("first_run", text("run-1")),
            ("last_run", text("run-1")),
            ("as_of", FactScalar::TimestampMs(2_000)),
        ]
        .map(|(member, value)| (member.to_owned(), value)),
    )
}

fn defect(problem: ResourceBookProblem, member: &str) -> ResourceBookDefect {
    ResourceBookDefect {
        problem,
        member: Some(member.to_owned()),
        fact_key: Some(KEY.to_owned()),
        schema_version: None,
    }
}

// A version 2 row reads back whole, `regenerated` in it and in its value, and so does one that ended
// `turns_uncounted`. A version 1 record reads as rows with none regenerated and is written back as
// version 2. Each version holds its own members: `regenerated` is unknown to a version 1 row and
// missing from a version 2 row without it. It is 0 or more and part of `value`.
#[test]
fn book_b4b1_c1_a_version_2_row_reads_back_and_a_version_1_row_reads_as_none_regenerated() {
    let ended = ResourceBookRow {
        state: ResourceBookState::Ended,
        end: Some(ResourceBookRowEnd {
            reason: ResourceBookEndReason::TurnsUncounted,
            by: Some("run-2".to_owned()),
        }),
        ..row()
    };
    for (case, row, end_reason) in [
        ("in force", row(), None),
        ("ended", ended, Some(text("turns_uncounted"))),
    ] {
        let book = book_of(row);
        let value = book.value(INSTANCE);
        let rows = rows_of(&value);
        assert_eq!(
            rows[0].get("schema_version"),
            Some(&text("actingcommand.resource-book.v2")),
            "{case}"
        );
        assert_eq!(
            rows[1].get("regenerated"),
            Some(&FactScalar::Integer(12)),
            "{case}"
        );
        assert_eq!(rows[1].get("end_reason"), end_reason.as_ref(), "{case}");
        assert_eq!(ResourceBook::read(&value, INSTANCE), Ok(book), "{case}");
    }

    let expected = book_of(ResourceBookRow {
        regenerated: 0,
        gains: 0,
        value: 70,
        ..row()
    });
    let read = ResourceBook::read(&record(VERSION_1, version_1_row()), INSTANCE)
        .expect("a version 1 record is still read");
    assert_eq!(read, expected);
    let mut written = version_1_row();
    written.insert("regenerated".to_owned(), FactScalar::Integer(0));
    assert_eq!(
        read.value(INSTANCE),
        record("actingcommand.resource-book.v2", written.clone()),
        "written again, it is version 2"
    );

    assert_eq!(
        ResourceBook::read(&record(VERSION_1, written), INSTANCE),
        Err(defect(ResourceBookProblem::MemberUnknown, "regenerated"))
    );
    assert_eq!(
        ResourceBook::read(
            &record("actingcommand.resource-book.v2", version_1_row()),
            INSTANCE
        ),
        Err(defect(ResourceBookProblem::MemberMissing, "regenerated"))
    );
    let mut book = ResourceBook::default();
    for (row, problem, member) in [
        (
            ResourceBookRow {
                regenerated: -1,
                value: 74,
                ..row()
            },
            ResourceBookProblem::MemberValueInvalid,
            "regenerated",
        ),
        (
            ResourceBookRow { value: 75, ..row() },
            ResourceBookProblem::RowInconsistent,
            "value",
        ),
    ] {
        assert_eq!(book.set_row(KEY, row), Err(defect(problem, member)));
    }
    assert!(book.is_empty(), "nothing was written");
}
