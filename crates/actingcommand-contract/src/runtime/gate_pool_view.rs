// SPDX-License-Identifier: AGPL-3.0-only

// POOL-VIEW (`runtime-client` 23; contracts/runtime-interface.md, "The pools of an application";
// the coordinator's ruling P5, its test T3): the rows of a `PoolView` answer are cut at their byte
// bound, in their order, and its total counts every row, so nothing is dropped unsaid. The pools,
// keys, names and numbers are made up; no Runtime, no clock.
//
// Workflow #522 BOOK-B5-1 (`runtime-client` 39; the coordinator's rulings of 12-26 on B5): a view that
// does not ask for the resource book is byte for byte the one of before, and a book that contradicts
// itself, its row or its view is no answer.

use super::*;
use serde_json::json;

/// A short row: the pool `pool.fixture_<index>` read from its fact, of constant capacity 100.
fn row(index: usize) -> PoolViewRow {
    PoolViewRow {
        pool: format!("pool.fixture_{index:04}"),
        source: PoolReadingSource::Fact,
        fact_key: Some(format!("resource.fixture_{index:04}")),
        current: Some(i64::try_from(index % 100).expect("a small index")),
        observed_at_unix_ms: Some(1_000),
        fresh_until_unix_ms: Some(61_000),
        pending: None,
        capacity: PoolViewCapacity {
            source: PoolCapacitySource::Constant,
            fact_key: None,
            value: Some(100),
            pending: None,
        },
        regenerating: None,
        valuation_name: None,
        valuation_unit: None,
        names: None,
        book: None,
    }
}

/// A long row, as a pack may write one: its capacity read from a fact, its regeneration rule, a
/// valuation name and unit at their bounds (128 and 32 bytes) and names in four languages.
fn long_row(index: usize) -> PoolViewRow {
    let mut long = row(index);
    long.capacity = PoolViewCapacity {
        source: PoolCapacitySource::Fact,
        fact_key: Some(format!("resource.fixture_{index:04}_capacity")),
        value: Some(160),
        pending: None,
    };
    long.regenerating = Some(PoolViewRegeneration {
        amount: 1,
        per_ms: 360_000,
    });
    long.valuation_name = Some("n".repeat(128));
    long.valuation_unit = Some("u".repeat(32));
    long.names = Some(GoalPageText(
        ["en", "fr", "de", "es"]
            .iter()
            .map(|locale| ((*locale).to_owned(), "t".repeat(120)))
            .collect(),
    ));
    long
}

/// The bytes `row` takes in an answer: its JSON and one separator.
fn bytes(row: &PoolViewRow) -> usize {
    serde_json::to_vec(row).expect("a row encodes").len() + 1
}

// T3. Twelve short rows: a bound that holds four and not five keeps the first four in their order,
// the total 12; exactly four rows' bytes keeps four; every row's bytes keeps all; less than the
// first row's keeps none, the total still 12. A catalog of the most pools (1024) of long rows
// passes the production bound (`MAX_POOL_VIEW_POOLS_BYTES`): the answer keeps the first rows that
// fit, the next one would not, and the total is 1024; the answer built of the cut holds together,
// fewer rows than its total.
#[test]
fn pool_view_t3_rows_past_the_byte_bound_are_cut_and_the_total_counts_every_row() {
    let rows = (0..12).map(row).collect::<Vec<_>>();
    let sizes = rows.iter().map(bytes).collect::<Vec<_>>();
    let four = sizes[..4].iter().sum::<usize>();

    let (kept, total) = cut_pool_view_rows(rows.clone(), four + sizes[4] - 1);
    assert_eq!(total, 12);
    assert_eq!(kept, rows[..4].to_vec());
    let (kept, total) = cut_pool_view_rows(rows.clone(), four);
    assert_eq!((kept, total), (rows[..4].to_vec(), 12));
    let (kept, total) = cut_pool_view_rows(rows.clone(), sizes.iter().sum());
    assert_eq!((kept, total), (rows.clone(), 12));
    let (kept, total) = cut_pool_view_rows(rows, sizes[0] - 1);
    assert_eq!((kept.len(), total), (0, 12));

    let catalog = (0..1024).map(long_row).collect::<Vec<_>>();
    let whole = catalog.iter().map(bytes).sum::<usize>();
    assert!(
        whole > MAX_POOL_VIEW_POOLS_BYTES,
        "the fixture passes the bound"
    );
    let (kept, total) = cut_pool_view_rows(catalog.clone(), MAX_POOL_VIEW_POOLS_BYTES);
    assert_eq!(total, 1024);
    assert!(
        !kept.is_empty() && kept.len() < catalog.len(),
        "{}",
        kept.len()
    );
    assert_eq!(kept, catalog[..kept.len()].to_vec());
    let taken = kept.iter().map(bytes).sum::<usize>();
    assert!(taken <= MAX_POOL_VIEW_POOLS_BYTES, "{taken}");
    assert!(
        taken + bytes(&catalog[kept.len()]) > MAX_POOL_VIEW_POOLS_BYTES,
        "the next row would not fit"
    );
    let view = PoolView {
        instance_alias: "fixture-instance-a".to_owned(),
        read_at_unix_ms: 1_000,
        as_of_ledger_position: 7,
        catalog_hash: Some(format!("sha256:{}", "a".repeat(64))),
        pools: kept,
        pools_total: total,
        book_in_use: None,
    };
    assert!(view.is_well_formed(), "{view:?}");
    assert!(
        u32::try_from(view.pools.len()).expect("a count") < view.pools_total,
        "a cut answer says so"
    );
}

/// The view of the pool `pool.fixture_0007`, asked for no book.
fn view() -> PoolView {
    PoolView {
        instance_alias: "fixture-instance-a".to_owned(),
        read_at_unix_ms: 5_000,
        as_of_ledger_position: 9,
        catalog_hash: Some("sha256:fixture".to_owned()),
        pools: vec![row(7)],
        pools_total: 1,
        book_in_use: None,
    }
}

/// A book in force: 4, a gain no reading showed in it, three runs since the reading at 1000.
const IN_FORCE: PoolViewBook = PoolViewBook {
    state: PoolBookState::InForce,
    current: Some(4),
    unconfirmed_gain: true,
    base_observed_at_unix_ms: Some(1_000),
    as_of_unix_ms: 3_000,
    runs: Some(3),
    stopped_by: None,
};

/// A book `stop` stopped.
const fn stopped(stop: PoolBookStop) -> PoolViewBook {
    PoolViewBook {
        state: PoolBookState::Stopped,
        current: None,
        unconfirmed_gain: false,
        stopped_by: Some(stop),
        ..IN_FORCE
    }
}

// b1. Without `with_book` the request and the answer are the bytes of revision 38: the request its
// two members, read back as one that does not ask (and so is one that writes `false`), the answer the
// text a Runtime of 38 answers, which names no book. Asked, the request carries `with_book: true`, and
// the answer `book_in_use` and, in the row, `book` with the members its state has and no other: in
// force without a gain it leaves `unconfirmed_gain` out, of a book that could not be read the base and
// the runs. Each word is the one the contract gives, and each reads back as it was.
#[test]
fn pool_view_b1_a_view_asked_without_the_book_is_the_one_before() {
    let request = |with_book: bool| RuntimeOperation::PoolView {
        instance_alias: "fixture-instance-a".to_owned(),
        with_book,
    };
    let before = r#"{"operation":"pool_view","instance_alias":"fixture-instance-a"}"#;
    let text = |request: &RuntimeOperation| serde_json::to_string(request).expect("a request");
    assert_eq!(text(&request(false)), before);
    let spelled =
        r#"{"operation":"pool_view","instance_alias":"fixture-instance-a","with_book":false}"#;
    for read in [before, spelled] {
        let read: RuntimeOperation = serde_json::from_str(read).expect("a request reads back");
        assert!(read == request(false), "{read:?}");
    }
    let asked = text(&request(true));
    assert_eq!(
        asked,
        r#"{"operation":"pool_view","instance_alias":"fixture-instance-a","with_book":true}"#
    );
    let read: RuntimeOperation = serde_json::from_str(&asked).expect("a request reads back");
    assert!(read == request(true), "{read:?}");

    let unasked = view();
    assert_eq!(
        serde_json::to_string(&unasked).expect("a view"),
        concat!(
            r#"{"instance_alias":"fixture-instance-a","read_at_unix_ms":5000,"#,
            r#""as_of_ledger_position":9,"catalog_hash":"sha256:fixture","pools":[{"#,
            r#""pool":"pool.fixture_0007","source":"fact","fact_key":"resource.fixture_0007","#,
            r#""current":7,"observed_at_unix_ms":1000,"fresh_until_unix_ms":61000,"#,
            r#""capacity":{"source":"constant","value":100}}],"pools_total":1}"#
        )
    );

    let base = json!({"base_observed_at_unix_ms": 1_000, "as_of_unix_ms": 3_000, "runs": 3});
    let with = |members: serde_json::Value| {
        let mut book = base.clone();
        for (member, value) in members.as_object().expect("the members") {
            book[member] = value.clone();
        }
        book
    };
    let word = |word: &str| with(json!({"state": "stopped", "stopped_by": word}));
    let unread = PoolViewBook {
        base_observed_at_unix_ms: None,
        runs: None,
        ..stopped(PoolBookStop::BookUnreadable)
    };
    for (book, expected) in [
        (
            IN_FORCE,
            with(json!({"state": "in_force", "current": 4, "unconfirmed_gain": true})),
        ),
        (
            PoolViewBook {
                unconfirmed_gain: false,
                ..IN_FORCE
            },
            with(json!({"state": "in_force", "current": 4})),
        ),
        (stopped(PoolBookStop::RunUnbooked), word("run_unbooked")),
        (stopped(PoolBookStop::Underflow), word("underflow")),
        (stopped(PoolBookStop::MaxRuns), word("max_runs")),
        (stopped(PoolBookStop::Takeover), word("takeover")),
        (stopped(PoolBookStop::OutsideInput), word("outside_input")),
        (stopped(PoolBookStop::Restart), word("restart")),
        (
            stopped(PoolBookStop::TurnsUncounted),
            word("turns_uncounted"),
        ),
        (stopped(PoolBookStop::BookUnwritten), word("book_unwritten")),
        (stopped(PoolBookStop::PastCapacity), word("past_capacity")),
        (
            unread,
            json!({"state": "stopped", "as_of_unix_ms": 3_000, "stopped_by": "book_unreadable"}),
        ),
    ] {
        let mut asked = view();
        asked.book_in_use = Some(true);
        asked.pools[0].book = Some(book);
        assert!(asked.is_well_formed(), "{asked:?}");
        let mut expected_view = serde_json::to_value(&unasked).expect("a view");
        expected_view["book_in_use"] = json!(true);
        expected_view["pools"][0]["book"] = expected;
        let answered = serde_json::to_value(&asked).expect("a view");
        assert_eq!(answered, expected_view);
        let read: PoolView = serde_json::from_value(answered).expect("a view reads back");
        assert_eq!(read, asked);
    }
    // The switch turned off: the view says so, and the key still waits for its reading.
    let mut off = view();
    off.book_in_use = Some(false);
    off.pools[0].book = Some(stopped(PoolBookStop::SwitchedOff));
    assert!(off.is_well_formed(), "{off:?}");
    let answered = serde_json::to_value(&off).expect("a view");
    assert_eq!(answered["book_in_use"], json!(false));
    assert_eq!(answered["pools"][0]["book"], word("switched_off"));
}

// b2. Every combination a Runtime does not answer is no answer to the client: in force without an
// amount, below zero or with a stop; stopped with an amount, with a gain or without a stop; no run
// booked; a base or its runs missing, but for a book that could not be read, which has neither; a book
// beside no reading, or beside a pool read from rows of a list; a book in a view that does not say
// whether books are in use, in force where they are not, stopped by the switch where they are.
#[test]
fn pool_view_b2_a_book_holds_together_or_the_view_does_not() {
    let unread = PoolViewBook {
        base_observed_at_unix_ms: None,
        runs: None,
        ..stopped(PoolBookStop::BookUnreadable)
    };
    let of = |book: PoolViewBook| {
        let mut view = view();
        view.book_in_use = Some(true);
        view.pools[0].book = Some(book);
        view
    };
    let held = stopped(PoolBookStop::RunUnbooked);
    for whole in [of(IN_FORCE), of(held), of(unread)] {
        assert!(whole.is_well_formed(), "{whole:?}");
    }
    for (case, book) in [
        (
            "in force, no amount",
            PoolViewBook {
                current: None,
                ..IN_FORCE
            },
        ),
        (
            "in force, below zero",
            PoolViewBook {
                current: Some(-1),
                ..IN_FORCE
            },
        ),
        (
            "in force, stopped by a run",
            PoolViewBook {
                stopped_by: Some(PoolBookStop::RunUnbooked),
                ..IN_FORCE
            },
        ),
        (
            "stopped, an amount",
            PoolViewBook {
                current: Some(4),
                ..held
            },
        ),
        (
            "stopped, a gain",
            PoolViewBook {
                unconfirmed_gain: true,
                ..held
            },
        ),
        (
            "stopped by nothing",
            PoolViewBook {
                stopped_by: None,
                ..held
            },
        ),
        (
            "no run",
            PoolViewBook {
                runs: Some(0),
                ..IN_FORCE
            },
        ),
        (
            "no runs named",
            PoolViewBook {
                runs: None,
                ..IN_FORCE
            },
        ),
        (
            "no base",
            PoolViewBook {
                base_observed_at_unix_ms: None,
                ..held
            },
        ),
        ("unreadable, a base", stopped(PoolBookStop::BookUnreadable)),
        (
            "unreadable, its runs",
            PoolViewBook {
                runs: Some(3),
                ..unread
            },
        ),
        ("in use, switched off", stopped(PoolBookStop::SwitchedOff)),
    ] {
        assert!(!of(book).is_well_formed(), "{case}");
    }

    let mut unsaid = of(IN_FORCE);
    unsaid.book_in_use = None;
    assert!(!unsaid.is_well_formed(), "whether books are in use unsaid");
    let mut off = of(IN_FORCE);
    off.book_in_use = Some(false);
    assert!(!off.is_well_formed(), "in force where no book is in use");
    let mut listed = of(IN_FORCE);
    listed.pools[0].source = PoolReadingSource::ListRows;
    assert!(!listed.is_well_formed(), "a book of a list's rows");
    let mut pending = of(held);
    pending.pools[0].current = None;
    pending.pools[0].observed_at_unix_ms = None;
    pending.pools[0].fresh_until_unix_ms = None;
    pending.pools[0].pending = Some(PoolReadingPending::Expired);
    assert!(!pending.is_well_formed(), "a book beside no reading");
    pending.pools[0].book = None;
    assert!(pending.is_well_formed(), "{pending:?}");
}
