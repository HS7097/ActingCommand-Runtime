// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B5-3 (`runtime-client` 41; the coordinator's rulings of 12-26 on B5;
// `contracts/runtime-interface.md`, "The goal page's needs and lines"), on the bench of
// `gate_522_book_b4a3`, A's books in use: a page of `needs` that asks for it (`GoalPageView.with_book`)
// names the pools whose holding the last evaluation took from A's resource book.
//
// - b2: a goal's own pool and a pool only a recipe reads are each named while their key's row is in
//   force, and nothing is once the keys are read again;
// - b3: where a holding came from moves no identity and no number.
//
// A's stored record needs 10 `top`, 4 of them in hand, and 100 `coin`. One `top` is made of 4 `low` by
// A's task. `low` has no valuation, so no goal of it reads its holding: only the recipe does. The
// items, the keys and the runs are made up. Nothing sleeps and nothing here reads a clock but the
// bench's manual one.

use super::*;
use crate::goal_needs::{RecordRoots, RecordsRoot};
use crate::goal_records::GOAL_RECORDS_SCHEMA_VERSION;
use actingcommand_contract::{
    GOAL_RECORDS_FACT_KEY, GoalPagePart, RuntimeChannel, parse_standard_pack_goal_tables,
};

const TOP: &str = "pool.top";
const LOW: &str = "pool.low";
const COIN: &str = "pool.coin";
/// The key `top` is read from; `low` is read from [`KEY_C`] and `coin` from [`KEY_A`].
const KEY_TOP: &str = "resource.neutral_top";
const ROSTER: &str = "inventory.list.fixture_roster";
/// When the roster is read and the record set: ten seconds before the bench's start.
const SET_AT: u64 = POLICY_NOW_UNIX_MS - 10_000;

fn effect(pool_id: &str, direction: &str, amount: u64) -> Value {
    json!({
        "pool_id": pool_id,
        "direction": direction,
        "amount": amount,
        "observation_source": "scan_verified",
        "confidence_milli": 1000
    })
}

// A's pool `id` read from `key`, which does not regenerate; `valued`, a goal on it has its terms.
fn read_pool(id: &str, key: &str, valued: bool) -> Value {
    let mut pool = json!({
        "id": id,
        "scope": {"kind": "instance", "instance_id": A},
        "capacity": 10_000,
        "projection": {"kind": "none"},
        "observation": {"kind": "fact", "fact_key": key},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": {"minimum_delay_ms": 60_000, "maximum_delay_ms": 300_000}
    });
    if valued {
        pool["valuation"] = json!({
            "name": "Fixture",
            "unit": "unit",
            "scale": 1,
            "base_weight_milli": 1000,
            "gap": {"rule": "shortfall_linear", "weight_milli": 100}
        });
    }
    pool
}

// The bench's catalog declared V2, A's task making one `top` of 4 `low` a run, over the three pools.
fn crafting() -> CatalogSources {
    let mut catalog = sources(KEY_A, "greater_than_or_equal");
    for source in [
        &mut catalog.tasks,
        &mut catalog.pools,
        &mut catalog.activity,
        &mut catalog.timeline,
    ] {
        let mut document: Value =
            serde_json::from_slice(&source.bytes).expect("the fixture's JSON");
        document["schema_version"] = json!(actingcommand_policy::SCHEDULING_SCHEMA_VERSION_V2);
        if let Some(events) = document.get_mut("events").and_then(Value::as_array_mut) {
            for event in events {
                event["validity"] = json!({"from_unix_ms": 0, "until_unix_ms": null});
            }
        }
        if document.get("tasks").is_some() {
            document["tasks"][0]["consumes"] = json!([effect(LOW, "consume", 4)]);
            document["tasks"][0]["produces"] = json!([effect(TOP, "produce", 1)]);
        }
        if document.get("pools").is_some() {
            document["pools"] = json!([
                read_pool(TOP, KEY_TOP, true),
                read_pool(LOW, KEY_C, false),
                read_pool(COIN, KEY_A, true)
            ]);
        }
        if let Some(profiles) = document.get_mut("profiles").and_then(Value::as_array_mut) {
            for profile in profiles {
                profile["goals"] = json!([]);
            }
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("the fixture's bytes");
    }
    catalog
}

// What the needs read of A's game: the three items, and a unit's one grade step of 10 `top` and 100
// `coin`.
fn roots() -> RecordRoots {
    let document = json!({
        "schema_version": "actingcommand.goal-tables.v1",
        "game": "neutral",
        "items": {
            "top": {"pool": TOP, "recipe": {"makes": 1, "from": {"low": 4}}},
            "low": {"pool": LOW},
            "coin": {"pool": COIN}
        },
        "tables": [{
            "name": "units",
            "progress": [{"fact_key": ROSTER, "key_column": "unit", "held_by": true,
                          "columns": ["grade"]}],
            "columns": [{"name": "grade", "read": ["grade"], "per": "class"}],
            "classes": {"all": {"grade": {"positions": [[0], [1]],
                                          "steps": [{"top": 10, "coin": 100}]}}},
            "keys": {"unit_a": {"class": "all"}}
        }]
    });
    let tables = parse_standard_pack_goal_tables(document.to_string().as_bytes(), "neutral")
        .unwrap_or_else(|issues| panic!("the fixture's tables read: {issues:?}"));
    let root = RecordsRoot {
        entries: BTreeMap::from([("raise".to_owned(), "units".to_owned())]),
        tables: Some((Arc::new(tables), format!("sha256:{}", "a".repeat(64)))),
    };
    RecordRoots::from([("fixture-game-a".to_owned(), root)])
}

fn text(value: &str) -> FactScalar {
    FactScalar::String(value.to_owned())
}

// A's fact `key` of `rows`, observed at [`SET_AT`], fresh for a minute.
fn rows_fact(key: &str, rows: Vec<BTreeMap<String, FactScalar>>) -> FactRecord {
    let mut fact = stored_fact(
        FactScope::Instance {
            instance_id: A.to_owned(),
        },
        key,
        ContractFactValue::RecordList(rows),
        &format!("snapshot:book-b5-3:{key}"),
        Vec::new(),
    );
    fact.observed_at_unix_ms = SET_AT;
    fact.expires_at_unix_ms = Some(SET_AT + 60_000);
    fact
}

// The roster, `unit_a` at grade 0.
fn roster() -> FactRecord {
    rows_fact(
        ROSTER,
        vec![BTreeMap::from([
            ("unit".to_owned(), text("unit_a")),
            ("grade".to_owned(), FactScalar::Integer(0)),
        ])],
    )
}

// A's stored goal records: `unit_a` to grade 1, as the goal edit stores them (no expiry).
fn records() -> FactRecord {
    let to = r#"{"grade":[1]}"#;
    let header = BTreeMap::from([
        ("row".to_owned(), text("header")),
        (
            "schema_version".to_owned(),
            text(GOAL_RECORDS_SCHEMA_VERSION),
        ),
        ("instance".to_owned(), text(A)),
    ]);
    let record = BTreeMap::from([
        ("row".to_owned(), text("record")),
        ("entry".to_owned(), text("raise")),
        ("key".to_owned(), text("unit_a")),
        ("to".to_owned(), text(to)),
        (
            "set_unix_ms".to_owned(),
            FactScalar::Integer(i64::try_from(SET_AT).expect("the fixture's time")),
        ),
        ("channel".to_owned(), text(RuntimeChannel::Cli.as_str())),
    ]);
    let mut fact = rows_fact(GOAL_RECORDS_FACT_KEY, vec![header, record]);
    fact.expires_at_unix_ms = None;
    fact.ttl_policy = None;
    fact.confidence_milli = 1_000;
    fact.resource_bundle_hash = format!("{:x}", Sha256::digest(to.as_bytes()));
    fact
}

// The bench of [`crafting`], A's books in use, the roster read and A's records set.
fn crafting_bench() -> Bench {
    let bench = Bench::new(&crafting(), &[A]);
    bench.evaluate();
    bench
        .host
        .set_goal_record_roots_for_test(Some(roots()))
        .expect("the needs' roots");
    bench
        .host
        .publish_list_reading_for_test(roster())
        .expect("the roster");
    bench
        .host
        .publish_goal_records_for_test(records())
        .expect("the records");
    bench
}

// Real readings of A's three keys, a second on: `top` 4, `low` and `coin` as given. When, and the
// events of the last two.
fn read_all(bench: &Bench, low: i64, coin: i64) -> (u64, String, String) {
    let at = bench.advance(1_000);
    bench.read(A, KEY_TOP, 4);
    let low = bench.read(A, KEY_C, low);
    let coin = bench.read(A, KEY_A, coin);
    (at, low, coin)
}

// 4 of `low`'s 12 booked by two runs on the reading `event` at `at`: 8 left.
fn book_low(bench: &Bench, event: &str, at: u64) {
    bench.book(
        A,
        KEY_C,
        &in_force(event, 12, at, 0, 4, 2, ("run-0", "run-1"), at),
    );
}

// A's rows of `needs` as they stand, asked for the book or not.
fn needs(bench: &Bench, with_book: bool) -> Vec<Value> {
    let receipt = bench.send(RuntimeOperation::GoalPageView {
        instance_alias: A.to_owned(),
        part: GoalPagePart::Needs,
        cursor: None,
        limit: None,
        with_book,
    });
    let Some(RuntimeResult::GoalPageViewed { page }) = receipt.result() else {
        panic!("a goal page: {receipt:?}");
    };
    assert!(!page.rows.is_empty(), "{page:?}");
    page.rows
        .iter()
        .map(|row| serde_json::to_value(row).expect("a row"))
        .collect()
}

// The same after an evaluation a second on, asked for the book.
fn evaluated(bench: &Bench) -> Vec<Value> {
    bench.advance(1_000);
    bench.evaluate();
    needs(bench, true)
}

// The row of the pool `pool_id`.
fn pool_row<'a>(rows: &'a [Value], pool_id: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["row"] == json!("pool") && row["pool_id"] == json!(pool_id))
        .unwrap_or_else(|| panic!("the row of {pool_id}: {rows:?}"))
}

// b2. Read alone, 12 `low` make 3 of the 6 `top` not in hand, and the page that asks names no pool, by
// an empty list. 60 of the 100 `coin` booked: the goal of `coin` holds 40, and `coin` is named. 4 of
// the 12 `low` booked too: 8 make 2, `low`'s own goal still knows no holding, and `low` is named beside
// `coin`. The page that does not ask is the same rows without the list. Both read again at what was
// booked: the numbers stay, and the list is empty.
#[test]
fn goal_page_b2_the_set_names_every_pool_whose_holding_came_from_the_book() {
    let bench = crafting_bench();
    let (at, low, coin) = read_all(&bench, 12, 100);
    let rows = evaluated(&bench);
    assert_eq!(rows[0]["booked_pools"], json!([]), "{rows:?}");
    assert_eq!(pool_row(&rows, TOP)["made"], json!(3));
    assert_eq!(pool_row(&rows, COIN)["goal"]["held"], json!(100));

    bench.book(A, KEY_A, &booked(&coin, at, 60));
    let rows = evaluated(&bench);
    assert_eq!(rows[0]["booked_pools"], json!([COIN]), "{rows:?}");
    assert_eq!(pool_row(&rows, TOP)["made"], json!(3));
    assert_eq!(pool_row(&rows, COIN)["goal"]["held"], json!(40));

    book_low(&bench, &low, at);
    let rows = evaluated(&bench);
    assert_eq!(rows[0]["booked_pools"], json!([COIN, LOW]), "{rows:?}");
    assert_eq!(pool_row(&rows, TOP)["made"], json!(2));
    assert_eq!(
        pool_row(&rows, LOW)["goal"],
        json!({"needed": 24, "stock": 0, "pending": "unresolved"})
    );
    let mut unasked = rows;
    unasked[0]
        .as_object_mut()
        .expect("the set's row")
        .shift_remove("booked_pools");
    assert_eq!(needs(&bench, false), unasked);

    read_all(&bench, 8, 40);
    let rows = evaluated(&bench);
    assert_eq!(rows[0]["booked_pools"], json!([]), "{rows:?}");
    assert_eq!(pool_row(&rows, TOP)["made"], json!(2));
    assert_eq!(pool_row(&rows, COIN)["goal"]["held"], json!(40));
    bench.close();
}

// b3. 8 `low` and 40 `coin`, first as what the book leaves of 12 and 100, then as read: the list of
// pools goes from both to none, and the set keeps its identity, with every other member of every row
// but the evaluation's time.
#[test]
fn goal_page_b3_where_a_holding_came_from_moves_no_identity() {
    let bench = crafting_bench();
    let (at, low, coin) = read_all(&bench, 12, 100);
    bench.book(A, KEY_A, &booked(&coin, at, 60));
    book_low(&bench, &low, at);
    let mut from_book = evaluated(&bench);
    read_all(&bench, 8, 40);
    let mut from_readings = evaluated(&bench);
    assert_eq!(from_book[0]["booked_pools"], json!([COIN, LOW]));
    assert_eq!(from_readings[0]["booked_pools"], json!([]));
    assert!(from_book[0]["identity"].is_string(), "{from_book:?}");
    assert_eq!(from_book[0]["identity"], from_readings[0]["identity"]);

    for rows in [&mut from_book, &mut from_readings] {
        let set = rows[0].as_object_mut().expect("the set's row");
        set.shift_remove("booked_pools");
        set.shift_remove("evaluated_at_unix_ms");
    }
    assert_eq!(from_book, from_readings);
    bench.close();
}
