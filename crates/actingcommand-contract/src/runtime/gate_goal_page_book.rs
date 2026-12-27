// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B5-3 (`runtime-client` 41; contracts/runtime-interface.md, "The goal page's needs
// and lines"; the coordinator's rulings of 12-26 on B5): a page of the goal page that does not ask for
// the resource book is byte for byte the one of before; one that asks names the pools whose holding
// came from it. The instance, the pools and the numbers are made up; no Runtime, no clock.

use super::*;

/// The page of the part `needs`, from its first row, asked for the book or not.
fn request(with_book: bool) -> RuntimeOperation {
    RuntimeOperation::GoalPageView {
        instance_alias: "fixture-instance-a".to_owned(),
        part: GoalPagePart::Needs,
        cursor: None,
        limit: None,
        with_book,
    }
}

/// The part's first row, with what it says of the book.
fn set(booked_pools: Option<Vec<&str>>) -> GoalPageRow {
    GoalPageRow::Set {
        evaluated_at_unix_ms: 5_000,
        identity: "fixture".to_owned(),
        tables_sha256: Some("sha256:fixture".to_owned()),
        records_set_at_unix_ms: 1_000,
        fresh_until_unix_ms: Some(61_000),
        current: true,
        booked_pools: booked_pools.map(|pools| pools.into_iter().map(str::to_owned).collect()),
    }
}

// b1. Without `with_book` the request and the row are the bytes of revision 40: the request its members
// of before, read back as one that does not ask (and so is one that writes `false`), the row the text a
// Runtime of 40 answers, which reads back as a row that says nothing of the book. Asked, the request
// carries `with_book: true` and is as valid, and the row ends with `booked_pools`, written when it is
// empty too; each reads back as it was.
#[test]
fn goal_page_b1_a_page_asked_without_the_book_is_the_one_before() {
    let text = |request: &RuntimeOperation| serde_json::to_string(request).expect("a request");
    let before = concat!(
        r#"{"operation":"goal_page_view","instance_alias":"fixture-instance-a","#,
        r#""part":{"part":"needs"}}"#
    );
    assert_eq!(text(&request(false)), before);
    let spelled = concat!(
        r#"{"operation":"goal_page_view","instance_alias":"fixture-instance-a","#,
        r#""part":{"part":"needs"},"with_book":false}"#
    );
    for read in [before, spelled] {
        let read: RuntimeOperation = serde_json::from_str(read).expect("a request reads back");
        assert!(read == request(false), "{read:?}");
    }
    let asked = text(&request(true));
    assert_eq!(
        asked,
        concat!(
            r#"{"operation":"goal_page_view","instance_alias":"fixture-instance-a","#,
            r#""part":{"part":"needs"},"with_book":true}"#
        )
    );
    let read: RuntimeOperation = serde_json::from_str(&asked).expect("a request reads back");
    assert!(read == request(true), "{read:?}");
    read.validate().expect("a page that asks for the book");

    let before = concat!(
        r#"{"row":"set","evaluated_at_unix_ms":5000,"identity":"fixture","#,
        r#""tables_sha256":"sha256:fixture","records_set_at_unix_ms":1000,"#,
        r#""fresh_until_unix_ms":61000,"current":true"#
    );
    for (pools, said) in [
        (None, "}"),
        (Some(Vec::new()), r#","booked_pools":[]}"#),
        (
            Some(vec!["pool.coin", "pool.low"]),
            r#","booked_pools":["pool.coin","pool.low"]}"#,
        ),
    ] {
        let row = set(pools);
        let written = serde_json::to_string(&row).expect("a row");
        assert_eq!(written, format!("{before}{said}"));
        let read: GoalPageRow = serde_json::from_str(&written).expect("a row reads back");
        assert_eq!(read, row);
    }
}
