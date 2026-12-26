// SPDX-License-Identifier: AGPL-3.0-only

// POOL-VIEW (`runtime-client` 23; contracts/runtime-interface.md, "The pools of an application";
// the coordinator's rulings P1 to P7 and its tests T1, T2 and T6, and its fix round 1, X1, X4 and
// X7), the host's half. The host runs a configured catalog (catalog-a declared V2) on two instances
// of one game, its Runtime clock a manual one, its pools those a game root writes:
// - a pool read from one fact through the ledger that regenerates one unit per ten-second period,
//   its capacity read from another fact, its valuation named;
// - a pool read from one fact through the ledger that does not regenerate, its capacity read from
//   another fact whose reading ends before its own (fix round 1, X1);
// - a pool read from rows of a list reading;
// - a pool observed through a task's outcome;
// - three pools read from their facts: one whose reading expires, one read below its minimum
//   confidence, one never read;
// - a pool the composition copies to each instance (`<id>@<alias>`), each copy read from its own
//   instance's fact.
// The readings are published as a package's run publishes them, ten seconds before the fixture's
// time. T1: `PoolView` reads each pool of the instance now, with its source, its time and its
// freshness, the regenerating one rising with the clock up to its capacity, each missing reading
// with its own word, the copy by the file's id, and the ledger does not move; once a capacity
// fact's reading has expired, the pool that does not regenerate keeps its reading and the
// regenerating one has none, pending with the capacity fact's word. T2: the names are copied, from
// the valuation and from a `goal-tables.json` item, or the pool keeps its id; X7: on a
// composer-mode host over a game root, through the request, from the root's accepted file. T6: the
// request's refusals carry no reading and no capacity, and nothing reaches the daemon's log; X4:
// the read's own refusal of an instance the policy inputs do not configure too. The pools, keys,
// items and numbers are made up; nothing sleeps.

use super::gate_383_ao4q::ledger_head;
use super::gate_rl1b::{GAME_A, POOL_A, SERVER_A};
use super::*;
use crate::host::pool_view::with_goal_table_names;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, GoalPageText, PoolCapacitySource, PoolReadingPending, PoolReadingSource, PoolView,
    PoolViewCapacity, PoolViewRegeneration, PoolViewRow, parse_standard_pack_goal_tables,
};
use serde_json::{Value, json};
use std::sync::Mutex;

const INSTANCE_A: &str = POLICY_INSTANCE_ALIAS;
const INSTANCE_B: &str = POLICY_INSTANCE_ALIAS_B;
/// X4: an instance the Runtime has that the policy inputs do not configure.
const UNCONFIGURED: &str = "fixture-instance-c";
const VIEWED: &str = "request_pool_view_completed";
/// When the fixture's readings are taken: ten seconds before the fixture's time.
const READ_AT: u64 = POLICY_NOW_UNIX_MS - 10_000;
/// The regenerating pool's period: one unit each.
const PERIOD_MS: u64 = 10_000;
/// How long the readings stay fresh: the reading of the regenerating pool, of the pool that does
/// not regenerate, of the copies and of the pool read below its confidence; the regenerating
/// pool's capacity's; the other capacity's; the expiring pool's; the list's.
const FRESH_MS: u64 = 120_000;
const CAPACITY_FRESH_MS: u64 = 100_000;
const FLAT_CAPACITY_FRESH_MS: u64 = 40_000;
const STALE_FRESH_MS: u64 = 30_000;
const LIST_FRESH_MS: u64 = 60_000;
/// The regenerating pool: read 5, its capacity read 8.
const REGEN: &str = "pool.regen";
const REGEN_KEY: &str = "resource.fixture_regen";
const REGEN_CAPACITY_KEY: &str = "resource.fixture_regen_capacity";
/// X1: the pool that does not regenerate: read 9, its capacity read 12.
const FLAT: &str = "pool.flat";
const FLAT_KEY: &str = "resource.fixture_flat";
const FLAT_CAPACITY_KEY: &str = "resource.fixture_flat_capacity";
/// The pool read from rows of a list: `item_a` 7 times 1 and `item_b` 2 times 10, so 27.
const LISTED: &str = "pool.listed";
const LIST_KEY: &str = "inventory.list.fixture_stock";
/// The pool observed through catalog-a's task's outcome.
const OUTCOME: &str = "pool.outcome";
const TASK: &str = "fixture.observe";
/// The pools read from their facts: read 3 and expiring; read 4 at confidence 100 (its minimum
/// is 500); never read.
const STALE: &str = "pool.stale";
const STALE_KEY: &str = "resource.fixture_stale";
const FAINT: &str = "pool.faint";
const FAINT_KEY: &str = "resource.fixture_faint";
const ABSENT: &str = "pool.absent";
const ABSENT_KEY: &str = "resource.fixture_absent";
/// The pool copied to each instance: instance A's copy read 11, instance B's read 22.
const COPY: &str = "pool.copy";
const COPY_KEY: &str = "resource.fixture_copy";
/// The game the T2 tables file is written for.
const TABLES_GAME: &str = "neutral";
/// T6: a frame bound that holds a request and a refusal but not the answer of the eight pools.
const FRAME_BYTES: usize = 1_024;
/// The readings, projections and capacities the fixture's views hold.
const HELD: [u64; 13] = [3, 4, 5, 6, 8, 9, 11, 12, 22, 27, 50, 100, 10_000];

// ---- The fixture

/// A pool of `alias`'s scope read from its own fact `fact_key` through the ledger (its minimum
/// confidence 500), of constant capacity `capacity`, that does not regenerate.
fn fact_pool(id: &str, alias: &str, fact_key: &str, capacity: u64) -> Value {
    json!({
        "id": id,
        "scope": {"kind": "instance", "instance_id": alias},
        "capacity": capacity,
        "projection": {"kind": "none"},
        "observation": {"kind": "fact", "fact_key": fact_key},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": null
    })
}

/// The fixture's pools, as a composed catalog holds them.
fn pools() -> Value {
    let mut regen = fact_pool(REGEN, INSTANCE_A, REGEN_KEY, 1);
    regen["capacity"] = json!({"type": "fact", "fact_key": REGEN_CAPACITY_KEY, "offset": 0});
    regen["projection"] = json!({"amount": 1, "per_ms": PERIOD_MS});
    regen["valuation"] =
        json!({"name": "Regen", "unit": "pt", "scale": 1, "base_weight_milli": 100});
    let mut flat = fact_pool(FLAT, INSTANCE_A, FLAT_KEY, 1);
    flat["capacity"] = json!({"type": "fact", "fact_key": FLAT_CAPACITY_KEY, "offset": 0});
    let listed = json!({
        "id": LISTED,
        "scope": {"kind": "instance", "instance_id": INSTANCE_A},
        "capacity": 10_000,
        "projection": {"kind": "none"},
        "observation": {
            "kind": "list_rows",
            "fact_key": LIST_KEY,
            "key_column": "id",
            "value_column": "count",
            "rows": [{"key": "item_a", "factor": 1}, {"key": "item_b", "factor": 10}]
        },
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": null
    });
    let outcome = json!({
        "id": OUTCOME,
        "scope": {"kind": "instance", "instance_id": INSTANCE_A},
        "capacity": 100,
        "projection": {"kind": "none"},
        "observation": {"kind": "outcome", "task_id": TASK, "outcome_key": "completed"},
        "group_delay": null
    });
    json!([
        regen,
        flat,
        listed,
        outcome,
        fact_pool(STALE, INSTANCE_A, STALE_KEY, 100),
        fact_pool(FAINT, INSTANCE_A, FAINT_KEY, 100),
        fact_pool(ABSENT, INSTANCE_A, ABSENT_KEY, 100),
        fact_pool(&format!("{COPY}@{INSTANCE_A}"), INSTANCE_A, COPY_KEY, 50),
        fact_pool(&format!("{COPY}@{INSTANCE_B}"), INSTANCE_B, COPY_KEY, 50),
    ])
}

/// catalog-a declared V2 (its events valid from 0), its task producing the regenerating pool, its
/// pools [`pools`], its profiles without goals.
fn sources() -> CatalogSources {
    let mut sources = policy_sources(1);
    for source in [
        &mut sources.tasks,
        &mut sources.pools,
        &mut sources.activity,
        &mut sources.timeline,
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
            document["tasks"][0]["produces"] = json!([{
                "pool_id": REGEN,
                "direction": "produce",
                "amount": 1,
                "observation_source": "scan_verified",
                "confidence_milli": 1000
            }]);
        }
        if document.get("pools").is_some() {
            document["pools"] = pools();
        }
        if let Some(profiles) = document.get_mut("profiles").and_then(Value::as_array_mut) {
            for profile in profiles {
                profile["goals"] = json!([]);
            }
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("the fixture's bytes");
    }
    sources
}

/// The policy inputs: the fixture's instance and a second of the same game and server, no
/// configured outcome (the outcome pool names the task's outcome, which the Runtime alone gives).
fn inputs() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    let mut other = facts.instances[0].clone();
    other.instance_id = INSTANCE_B.to_owned();
    facts.instances.push(other);
    facts
}

/// The host of the two instances on `clock`, its configuration `adjust`ed, the fixture's catalog
/// configured directly (compiled first, so a refusal names its issues), no pool snapshot
/// configured.
fn start(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    adjust: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    let sources = sources();
    if let Err(failure) = actingcommand_policy::compile_catalog(&sources) {
        panic!(
            "the fixture's catalog compiles: {:?}",
            failure.diagnostics()
        );
    }
    let host = registered(root, clock, &[INSTANCE_A, INSTANCE_B], adjust);
    host.activate_policy_catalog(&sources)
        .expect("the catalog, configured directly");
    host
}

/// The host on `clock` of the instances `aliases`, one fake device each, its policy inputs
/// [`inputs`] (which configure the fixture's two instances alone) with no pool snapshot, its
/// configuration `adjust`ed; no catalog.
fn registered(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    aliases: &[&str],
    adjust: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    let mut resources = policy_resources();
    resources.pools.clear();
    let provider = FakeProvider::from_entries(aliases.iter().copied().map(|alias| {
        (
            alias.to_owned(),
            instance_id(),
            Arc::new(FakeState::default()),
        )
    }));
    RuntimeHost::start(
        adjust(
            config(root)
                .with_policy_inputs(PolicyInputSnapshot::new(inputs(), resources))
                .with_runtime_clock(clock.clone()),
        ),
        Arc::new(provider),
    )
    .expect("the runtime host")
}

/// `alias`'s reading of `key`, `value`, as a package's run publishes it (no input invalidation),
/// taken at [`READ_AT`], fresh for `fresh_ms`, at `confidence`.
fn reading(
    alias: &str,
    key: &str,
    value: i64,
    fresh_ms: u64,
    confidence: u16,
    label: &str,
) -> FactRecord {
    let mut record = stored_fact(
        FactScope::Instance {
            instance_id: alias.to_owned(),
        },
        key,
        ContractFactValue::Integer(value),
        &format!("run:fixture/frame:{label}/k2"),
        Vec::new(),
    );
    record.observed_at_unix_ms = READ_AT;
    record.expires_at_unix_ms = Some(READ_AT + fresh_ms);
    record.confidence_milli = confidence;
    record.source_detector = format!(
        "{}task/k2",
        actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX
    );
    record
}

/// The list of instance A the listed pool reads: `item_a` 7 and `item_b` 2.
fn stock_list() -> FactRecord {
    let row = |key: &str, count: i64| {
        BTreeMap::from([
            ("id".to_owned(), FactScalar::String(key.to_owned())),
            ("count".to_owned(), FactScalar::Integer(count)),
        ])
    };
    let mut record = stored_fact(
        FactScope::Instance {
            instance_id: INSTANCE_A.to_owned(),
        },
        LIST_KEY,
        ContractFactValue::RecordList(vec![row("item_a", 7), row("item_b", 2)]),
        "snapshot:pool-view-stock",
        Vec::new(),
    );
    record.observed_at_unix_ms = READ_AT;
    record.expires_at_unix_ms = Some(READ_AT + LIST_FRESH_MS);
    record
}

/// Publishes the fixture's readings: no reading of [`ABSENT_KEY`].
fn publish_readings(host: &RuntimeHost) {
    for record in [
        reading(INSTANCE_A, REGEN_KEY, 5, FRESH_MS, 990, "regen"),
        reading(
            INSTANCE_A,
            REGEN_CAPACITY_KEY,
            8,
            CAPACITY_FRESH_MS,
            990,
            "regen-capacity",
        ),
        reading(INSTANCE_A, FLAT_KEY, 9, FRESH_MS, 990, "flat"),
        reading(
            INSTANCE_A,
            FLAT_CAPACITY_KEY,
            12,
            FLAT_CAPACITY_FRESH_MS,
            990,
            "flat-capacity",
        ),
        reading(INSTANCE_A, STALE_KEY, 3, STALE_FRESH_MS, 990, "stale"),
        reading(INSTANCE_A, FAINT_KEY, 4, FRESH_MS, 100, "faint"),
        reading(INSTANCE_A, COPY_KEY, 11, FRESH_MS, 990, "copy-a"),
        reading(INSTANCE_B, COPY_KEY, 22, FRESH_MS, 990, "copy-b"),
    ] {
        host.publish_fact(record).expect("a reading is published");
    }
    host.publish_list_reading_for_test(stock_list())
        .expect("the list is published");
}

/// `alias`'s view, read on `client`'s connection of the CLI.
fn read(client: &mut TestClient, alias: &str) -> PoolView {
    let request = client.request(RuntimeOperation::PoolView {
        instance_alias: alias.to_owned(),
        with_book: false,
    });
    let receipt = client.send(&request);
    assert_eq!(receipt.outcome().code().as_str(), VIEWED, "{receipt:?}");
    let Some(RuntimeResult::PoolViewed { view }) = receipt.result() else {
        panic!("a pool view: {receipt:?}");
    };
    assert!(view.is_well_formed(), "{view:?}");
    (**view).clone()
}

/// The row of `id` among `rows`.
fn row_of<'a>(rows: &'a [PoolViewRow], id: &str) -> &'a PoolViewRow {
    rows.iter()
        .find(|row| row.pool == id)
        .unwrap_or_else(|| panic!("the row of {id}: {rows:?}"))
}

/// The pools `view` names.
fn ids(view: &PoolView) -> BTreeSet<&str> {
    view.pools.iter().map(|row| row.pool.as_str()).collect()
}

fn constant(value: u64) -> PoolViewCapacity {
    PoolViewCapacity {
        source: PoolCapacitySource::Constant,
        fact_key: None,
        value: Some(value),
        pending: None,
    }
}

/// A capacity read from its fact `key`: `value`, or, without one, `expired`.
fn read_capacity(key: &str, value: Option<u64>) -> PoolViewCapacity {
    PoolViewCapacity {
        source: PoolCapacitySource::Fact,
        fact_key: Some(key.to_owned()),
        value,
        pending: value.is_none().then_some(PoolReadingPending::Expired),
    }
}

/// The row of a pool read from its fact `key`: `current`, observed at [`READ_AT`], fresh until
/// `fresh_until`, of constant capacity `capacity`.
fn known(id: &str, key: &str, current: i64, fresh_until: u64, capacity: u64) -> PoolViewRow {
    PoolViewRow {
        pool: id.to_owned(),
        source: PoolReadingSource::Fact,
        fact_key: Some(key.to_owned()),
        current: Some(current),
        observed_at_unix_ms: Some(READ_AT),
        fresh_until_unix_ms: Some(fresh_until),
        pending: None,
        capacity: constant(capacity),
        regenerating: None,
        valuation_name: None,
        valuation_unit: None,
        names: None,
        book: None,
    }
}

/// The row of a pool read from its fact `key` that has no reading, for `pending`; capacity 100.
fn without(id: &str, key: &str, pending: PoolReadingPending) -> PoolViewRow {
    PoolViewRow {
        current: None,
        observed_at_unix_ms: None,
        fresh_until_unix_ms: None,
        pending: Some(pending),
        ..known(id, key, 0, 0, 100)
    }
}

/// The regenerating pool's row at `current`: observed at [`READ_AT`], fresh until its capacity's
/// reading ends (before its own), its capacity 8 read from its fact, one unit per period.
fn regen_row(current: i64) -> PoolViewRow {
    PoolViewRow {
        capacity: read_capacity(REGEN_CAPACITY_KEY, Some(8)),
        regenerating: Some(PoolViewRegeneration {
            amount: 1,
            per_ms: PERIOD_MS,
        }),
        valuation_name: Some("Regen".to_owned()),
        valuation_unit: Some("pt".to_owned()),
        ..known(REGEN, REGEN_KEY, current, READ_AT + CAPACITY_FRESH_MS, 0)
    }
}

/// X1: the regenerating pool's row once its capacity's reading has expired, its own still fresh:
/// no reading, its `pending` the capacity fact's word, `expired`, as its `capacity.pending` is.
fn regen_without_capacity_row() -> PoolViewRow {
    PoolViewRow {
        current: None,
        observed_at_unix_ms: None,
        fresh_until_unix_ms: None,
        pending: Some(PoolReadingPending::Expired),
        capacity: read_capacity(REGEN_CAPACITY_KEY, None),
        ..regen_row(0)
    }
}

/// X1: the row of the pool that does not regenerate, read 9 at [`READ_AT`]. While its capacity's
/// reading is fresh: its capacity 12, fresh until that reading ends (before its own). Once it has
/// expired: the same reading, fresh until its own record ends, no `pending`, its capacity
/// `expired`.
fn flat_row(capacity_fresh: bool) -> PoolViewRow {
    let (fresh_until, capacity) = if capacity_fresh {
        (READ_AT + FLAT_CAPACITY_FRESH_MS, Some(12))
    } else {
        (READ_AT + FRESH_MS, None)
    };
    PoolViewRow {
        capacity: read_capacity(FLAT_CAPACITY_KEY, capacity),
        ..known(FLAT, FLAT_KEY, 9, fresh_until, 0)
    }
}

/// The listed pool's row: 27 from the list read at [`READ_AT`], fresh as the list.
fn listed_row() -> PoolViewRow {
    PoolViewRow {
        source: PoolReadingSource::ListRows,
        ..known(LISTED, LIST_KEY, 27, READ_AT + LIST_FRESH_MS, 10_000)
    }
}

/// The outcome pool's row: no fact, no reading, `not_observable`.
fn outcome_row() -> PoolViewRow {
    PoolViewRow {
        source: PoolReadingSource::Outcome,
        fact_key: None,
        current: None,
        observed_at_unix_ms: None,
        fresh_until_unix_ms: None,
        pending: Some(PoolReadingPending::NotObservable),
        ..known(OUTCOME, "", 0, 0, 100)
    }
}

/// The copy's row on an instance, read `current`, by the file's id.
fn copy_row(current: i64) -> PoolViewRow {
    known(COPY, COPY_KEY, current, READ_AT + FRESH_MS, 50)
}

// T1. At the fixture's time (one period after the readings) instance A's view holds its eight
// pools, each once, the copy by the file's id, and no pool of instance B's alone: the regenerating
// pool 6 (5 and one period), observed when it was read, fresh until its capacity's reading ends,
// its capacity 8 read from its fact, its rule one unit per period; the pool that does not
// regenerate 9, fresh until its capacity's reading ends, its capacity 12 read from its fact; the
// listed pool 27 from its list, fresh as the list; the outcome pool `not_observable`; the expiring
// pool 3; the pool read below its confidence `low_confidence`; the pool never read `missing`; the
// copy 11. Instance B's view holds its copy alone, 22. Two and a half periods after the readings
// the regenerating pool reads 7; five periods after, 8, its capacity, though five periods add 5,
// the expiring pool's reading is `expired`, and (X1) the pool that does not regenerate, its
// capacity's reading expired, still reads 9, fresh until its own record ends, its capacity
// `expired`. Eleven periods after (X1), the regenerating pool's capacity's reading expired and its
// own still fresh, it has no reading, its `pending` the capacity fact's `expired`, as its
// capacity's. Every view is read at the Runtime's clock, and the ledger's head is the same before
// and after each read.
#[test]
fn pool_view_t1_each_pool_is_read_now_from_its_source_and_nothing_is_recorded() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, &clock, |config| config);
    publish_readings(&host);
    let mut client = TestClient::connect(&host);

    let head = ledger_head(&mut client);
    let first = read(&mut client, INSTANCE_A);
    assert_eq!(ledger_head(&mut client), head, "the read records nothing");
    assert_eq!(first.instance_alias, INSTANCE_A);
    assert_eq!(first.read_at_unix_ms, POLICY_NOW_UNIX_MS);
    assert!(
        first
            .catalog_hash
            .as_deref()
            .is_some_and(|hash| hash.starts_with("sha256:")),
        "{first:?}"
    );
    assert_eq!(first.pools_total, 8);
    assert_eq!(
        ids(&first),
        BTreeSet::from([REGEN, FLAT, LISTED, OUTCOME, STALE, FAINT, ABSENT, COPY])
    );
    let rows = first.pools.as_slice();
    assert_eq!(row_of(rows, REGEN), &regen_row(6));
    assert_eq!(row_of(rows, FLAT), &flat_row(true));
    assert_eq!(row_of(rows, LISTED), &listed_row());
    assert_eq!(row_of(rows, OUTCOME), &outcome_row());
    assert_eq!(
        row_of(rows, STALE),
        &known(STALE, STALE_KEY, 3, READ_AT + STALE_FRESH_MS, 100)
    );
    assert_eq!(
        row_of(rows, FAINT),
        &without(FAINT, FAINT_KEY, PoolReadingPending::LowConfidence)
    );
    assert_eq!(
        row_of(rows, ABSENT),
        &without(ABSENT, ABSENT_KEY, PoolReadingPending::Missing)
    );
    assert_eq!(row_of(rows, COPY), &copy_row(11));

    let head = ledger_head(&mut client);
    let other = read(&mut client, INSTANCE_B);
    assert_eq!(ledger_head(&mut client), head, "the read records nothing");
    assert_eq!(
        (other.pools.clone(), other.pools_total),
        (vec![copy_row(22)], 1)
    );

    advance_manual_clock_to(&clock, READ_AT + 25_000);
    let head = ledger_head(&mut client);
    let later = read(&mut client, INSTANCE_A);
    assert_eq!(ledger_head(&mut client), head, "the read records nothing");
    assert_eq!(later.read_at_unix_ms, READ_AT + 25_000);
    assert_eq!(row_of(&later.pools, REGEN), &regen_row(7));
    assert_eq!(row_of(&later.pools, FLAT), &flat_row(true));
    assert_eq!(row_of(&later.pools, STALE).current, Some(3));

    advance_manual_clock_to(&clock, READ_AT + 50_000);
    let head = ledger_head(&mut client);
    let last = read(&mut client, INSTANCE_A);
    assert_eq!(ledger_head(&mut client), head, "the read records nothing");
    assert_eq!(
        row_of(&last.pools, REGEN),
        &regen_row(8),
        "held to its capacity"
    );
    assert_eq!(
        row_of(&last.pools, FLAT),
        &flat_row(false),
        "its reading stands without its capacity"
    );
    assert_eq!(
        row_of(&last.pools, STALE),
        &without(STALE, STALE_KEY, PoolReadingPending::Expired)
    );
    assert_eq!(row_of(&last.pools, LISTED), &listed_row());
    assert_eq!(last.pools_total, 8);

    advance_manual_clock_to(&clock, READ_AT + 110_000);
    let head = ledger_head(&mut client);
    let unbounded = read(&mut client, INSTANCE_A);
    assert_eq!(ledger_head(&mut client), head, "the read records nothing");
    assert_eq!(
        row_of(&unbounded.pools, REGEN),
        &regen_without_capacity_row(),
        "no projection without its capacity"
    );
    assert_eq!(row_of(&unbounded.pools, FLAT), &flat_row(false));
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}

/// The T2 tables file: two items, `card` on the listed pool and `coin` on the regenerating pool
/// (an accepted file names a pool by one item at most: its reader refuses a second,
/// `table_pool_duplicate`); names for `card` alone, in two languages.
fn goal_tables() -> Value {
    json!({
        "schema_version": "actingcommand.goal-tables.v1",
        "game": TABLES_GAME,
        "items": {
            "card": {"pool": LISTED},
            "coin": {"pool": REGEN}
        },
        "tables": [{
            "name": "units",
            "progress": [{"fact_key": "inventory.list.fixture_roster", "key_column": "unit",
                          "held_by": true, "columns": ["grade"]}],
            "columns": [{"name": "grade", "read": ["grade"], "per": "class"}],
            "classes": {"all": {"grade": {"positions": [[0], [1]],
                                          "steps": [{"card": 10, "coin": 300}]}}},
            "keys": {"unit_a": {"class": "all"}}
        }],
        "names": {"items": {"card": {"en": "Stock card", "fr": "Carte de stock"}}}
    })
}

// T2. On the configured catalog (no game root, so no tables): the regenerating pool's row carries
// its valuation's name and unit as written, every other row neither, and no row names. With an
// accepted tables file: the listed pool takes the names of `card`, the item that names it, in both
// languages as written; the regenerating pool, whose item `coin` has no names, keeps its
// valuation's and takes none; the pool never read, which no item names, is shown by its id alone.
// Nothing else of a row changes; without tables nothing does.
#[test]
fn pool_view_t2_names_are_copied_from_the_valuation_and_the_goal_tables_else_the_id_alone() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, &clock, |config| config);
    publish_readings(&host);
    let mut client = TestClient::connect(&host);
    let view = read(&mut client, INSTANCE_A);
    let names = |row: &PoolViewRow| {
        (
            row.valuation_name.clone(),
            row.valuation_unit.clone(),
            row.names.clone(),
        )
    };
    assert_eq!(
        names(row_of(&view.pools, REGEN)),
        (Some("Regen".to_owned()), Some("pt".to_owned()), None)
    );
    for id in [FLAT, LISTED, OUTCOME, STALE, FAINT, ABSENT, COPY] {
        assert_eq!(names(row_of(&view.pools, id)), (None, None, None), "{id}");
    }

    let tables = parse_standard_pack_goal_tables(goal_tables().to_string().as_bytes(), TABLES_GAME)
        .unwrap_or_else(|issues| panic!("the fixture's tables read: {issues:?}"));
    let named = with_goal_table_names(view.pools.clone(), Some(&tables));
    assert_eq!(
        row_of(&named, LISTED).names,
        Some(GoalPageText(vec![
            ("en".to_owned(), "Stock card".to_owned()),
            ("fr".to_owned(), "Carte de stock".to_owned()),
        ]))
    );
    assert_eq!(
        names(row_of(&named, REGEN)),
        (Some("Regen".to_owned()), Some("pt".to_owned()), None)
    );
    let absent = row_of(&named, ABSENT);
    assert_eq!(
        (absent.pool.as_str(), names(absent)),
        (ABSENT, (None, None, None))
    );
    for (before, after) in view.pools.iter().zip(&named) {
        let mut unnamed = after.clone();
        unnamed.names = None;
        assert_eq!(&unnamed, before);
    }
    assert_eq!(with_goal_table_names(view.pools.clone(), None), view.pools);
    drop(client);
    host.close().expect("close the host");
}

// ---- Fix round 1, X7: the names through the request, on a game root (`gate_455_rr4b1`'s host
// part, its root without `goals.json`)

/// The root's one rule and its package.
const ROOT_TASK: &str = "fixture.records";

/// The root's `goal-tables.json`: one item, `coin`, the one that names the root's pool, with names
/// in two languages; one table of one class and one key, as T2's.
fn root_tables() -> Value {
    json!({
        "schema_version": "actingcommand.goal-tables.v1",
        "game": GAME_A,
        "items": {"coin": {"pool": POOL_A}},
        "tables": [{
            "name": "units",
            "progress": [{"fact_key": "inventory.list.fixture_roster", "key_column": "unit",
                          "held_by": true, "columns": ["grade"]}],
            "columns": [{"name": "grade", "read": ["grade"], "per": "class"}],
            "classes": {"all": {"grade": {"positions": [[0], [1]], "steps": [{"coin": 300}]}}},
            "keys": {"unit_a": {"class": "all"}}
        }],
        "names": {"items": {"coin": {"en": "Coin", "fr": "Piece"}}}
    })
}

/// The game root below `packs` (`gate_455_rr4b1`'s): its bundle, its `schedule.json` with the one
/// rule (due at every evaluation, producing the pool, whose valuation names its step and its
/// importance), the package and [`root_tables`].
pub(super) fn place_game_root(packs: &Path) {
    let game = packs.join(GAME_A);
    super::gate_rl1b::write_json(
        &game.join("bundle.json"),
        &super::gate_rl1b::bundle(GAME_A, SERVER_A, &[ROOT_TASK]),
    );
    let mut produces = super::gate_rl1b::rule(ROOT_TASK, ROOT_TASK, 100, Some(POOL_A));
    produces["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": 1,
                     "anchor_ms": 0}
    });
    produces["loop_budget"]["window_iteration_limit"] = json!(16);
    produces["loop_budget"]["max_runtime_ms"] = json!(3_600_000);
    let mut activity = super::gate_rl1b::profiles("", Some(POOL_A));
    for profile in &mut activity {
        profile["max_window_iterations"] = json!(16);
    }
    let mut valued = super::gate_rl1b::pool(POOL_A);
    valued["valuation"]["gap"] = json!({"rule": "shortfall_linear", "weight_milli": 100});
    super::gate_rl1b::write_json(
        &game.join("schedule.json"),
        &json!({
            "schema_version": "actingcommand.schedule.v1",
            "requires": [],
            "rules": [produces],
            "pools": [valued],
            "activity": activity,
            "timeline": [],
            "held": []
        }),
    );
    super::gate_442_rem1::write_package(&game.join(ROOT_TASK), ROOT_TASK, None, None);
    super::gate_rl1b::write_json(&game.join("goal-tables.json"), &root_tables());
}

/// The two instances of the game on its one server, each with its reading of the pool
/// (`resource.primary`): 10, a minute before the fixture's time (`gate_455_rr4b1`'s).
pub(super) fn root_inputs() -> EvaluationFacts {
    let mut inputs = policy_facts();
    inputs.outcomes.clear();
    inputs.instances = [INSTANCE_A, INSTANCE_B]
        .into_iter()
        .map(|alias| InstanceSnapshot {
            instance_id: alias.to_owned(),
            server_id: SERVER_A.to_owned(),
            game_id: GAME_A.to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec![
                actingcommand_policy::STANDARD_PACK_OPERATION_ID.to_owned(),
            ],
            preferred_task_ids: Vec::new(),
        })
        .collect();
    for alias in [INSTANCE_A, INSTANCE_B] {
        inputs.facts.push(actingcommand_policy::ObservedFact {
            scope: actingcommand_policy::ScopeSelector::Instance {
                instance_id: alias.to_owned(),
            },
            fact_key: "resource.primary".to_owned(),
            value: actingcommand_policy::FactValue::Integer(10),
            observed_at_unix_ms: POLICY_NOW_UNIX_MS - 60_000,
            expires_at_unix_ms: Some(POLICY_NOW_UNIX_MS + 86_400_000),
            confidence_milli: 1000,
        });
    }
    inputs
}

// T2, fix round 1 (X7): the names through the request. A composer-mode host over the game root,
// after its first policy cycle (which composes the root, and whose workbench check reads the
// root's `goal-tables.json` and keeps it accepted): `PoolView` of instance A answers the root's
// pool, by the file's id, with the names the root's file gives `coin`, the item that names it, in
// both languages as written, taken from what the workbench keeps of the instance's game.
#[test]
fn pool_view_t2_on_a_game_root_the_request_copies_the_names_of_its_accepted_goal_tables() {
    let state = TempDir::new().expect("state root");
    let packs = TempDir::new().expect("standard-pack root");
    place_game_root(packs.path());
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let provider = FakeProvider::from_entries([INSTANCE_A, INSTANCE_B].map(|alias| {
        (
            alias.to_owned(),
            instance_id(),
            Arc::new(FakeState::default()),
        )
    }));
    let host = RuntimeHost::start(
        config(&state)
            .with_policy_inputs(PolicyInputSnapshot::new(root_inputs(), policy_resources()))
            .with_runtime_clock(clock.clone())
            .with_standard_packs_root(Some(packs.path().to_owned()))
            .with_standard_pack_schedule(true),
        Arc::new(provider),
    )
    .expect("start the composer-mode host");
    host.capacity_sampler_for_test().expect("capacity owner")().expect("capacity sample");
    host.evaluate_policy_cycle_with_test_inputs(
        &root_inputs(),
        &super::gate_rl1b::resources(&[POOL_A]),
        EvaluationTime {
            unix_ms: POLICY_NOW_UNIX_MS,
            monotonic_ms: POLICY_NOW_UNIX_MS,
        },
        7,
        PolicyTrigger::FactsChanged,
    )
    .unwrap_or_else(|error| panic!("evaluate the policy: {error}"))
    .evaluation
    .expect("a full evaluation");

    let mut client = TestClient::connect(&host);
    let view = read(&mut client, INSTANCE_A);
    assert_eq!(
        row_of(&view.pools, POOL_A).names,
        Some(GoalPageText(vec![
            ("en".to_owned(), "Coin".to_owned()),
            ("fr".to_owned(), "Piece".to_owned()),
        ]))
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the composer-mode host");
}

/// The daemon's log, as actingd's reporter writes it: the warnings the host records.
#[derive(Default)]
struct DaemonLog {
    warnings: Mutex<Vec<Outcome>>,
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.warnings
            .lock()
            .expect("daemon log")
            .push(outcome.clone());
    }
}

/// Every number `value` holds, at any depth, and every member's name.
fn numbers_and_names(value: &Value, numbers: &mut Vec<u64>, names: &mut Vec<String>) {
    match value {
        Value::Number(number) => numbers.extend(number.as_u64()),
        Value::Array(items) => {
            for item in items {
                numbers_and_names(item, numbers, names);
            }
        }
        Value::Object(members) => {
            for (name, member) in members {
                names.push(name.clone());
                numbers_and_names(member, numbers, names);
            }
        }
        _ => {}
    }
}

/// That `receipt`'s outcome carries no member of a view (`pools`, `current`, `capacity`) and none
/// of [`HELD`].
#[track_caller]
fn carries_no_reading(receipt: &RuntimeReceipt) {
    let outcome = serde_json::to_value(receipt.outcome()).expect("the outcome encodes");
    let (mut numbers, mut names) = (Vec::new(), Vec::new());
    numbers_and_names(&outcome, &mut numbers, &mut names);
    assert!(
        numbers.iter().all(|number| !HELD.contains(number)),
        "{outcome}"
    );
    assert!(
        names
            .iter()
            .all(|name| !["pools", "current", "capacity"].contains(&name.as_str())),
        "{outcome}"
    );
}

// T6. The request's `Debug` names its kind alone. On a host whose frame holds a refusal but not
// the answer of eight pools, the read is refused `runtime_read_too_large_for_frame` after the view
// was read (its `actual_bytes` past the frame), and a read of an alias no instance has is refused
// `instance_unknown`. Neither outcome carries a member of a view (`pools`, `current`, `capacity`)
// or any of the readings, projections and capacities the view held (3, 4, 5, 6, 8, 9, 11, 12, 22,
// 27, 50, 100, 10 000): its numbers are the frame's byte counts. Nothing is appended to the ledger
// and no warning reaches the daemon's log; the next request is answered.
#[test]
fn pool_view_t6_a_refusal_carries_no_reading_and_nothing_is_logged() {
    assert_eq!(
        format!(
            "{:?}",
            RuntimeOperation::PoolView {
                instance_alias: INSTANCE_A.to_owned(),
                with_book: false,
            }
        ),
        "RuntimeOperation::PoolView(<redacted>)"
    );

    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let log = Arc::new(DaemonLog::default());
    let host = start(&root, &clock, |config| {
        config
            .with_maximum_frame_bytes(FRAME_BYTES)
            .with_daemon_reporter(log.clone())
    });
    publish_readings(&host);
    let warned = log.warnings.lock().expect("daemon log").len();
    let recorded = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .len();
    let mut client = TestClient::connect(&host);

    let too_large = client.send(&client.request(RuntimeOperation::PoolView {
        instance_alias: INSTANCE_A.to_owned(),
        with_book: false,
    }));
    assert_eq!(
        (too_large.state(), too_large.outcome().code().as_str()),
        (
            RuntimeReceiptState::Denied,
            "runtime_read_too_large_for_frame"
        ),
        "{too_large:?}"
    );
    assert!(too_large.result().is_none(), "{too_large:?}");
    let actual = too_large
        .outcome()
        .value("actual_bytes")
        .and_then(Value::as_u64)
        .expect("the answer's bytes");
    assert!(
        actual > u64::try_from(FRAME_BYTES).expect("a frame bound"),
        "{actual}"
    );
    let unknown = client.send(&client.request(RuntimeOperation::PoolView {
        instance_alias: "fixture-instance-unknown".to_owned(),
        with_book: false,
    }));
    assert_eq!(
        (unknown.state(), unknown.outcome().code().as_str()),
        (RuntimeReceiptState::Denied, "instance_unknown"),
        "{unknown:?}"
    );

    for receipt in [&too_large, &unknown] {
        carries_no_reading(receipt);
    }
    assert_eq!(
        host.query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events")
            .len(),
        recorded,
        "nothing is appended"
    );
    assert_eq!(
        log.warnings.lock().expect("daemon log").len(),
        warned,
        "no warning reaches the daemon's log"
    );
    let health = client.send(&client.request(RuntimeOperation::Health));
    assert_eq!(health.state(), RuntimeReceiptState::Completed);
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}

// T6, fix round 1 (X4): the read's own refusal. On a host that has, beside the fixture's two
// instances, a third the policy inputs do not configure, the fixture's readings published, a read
// of the third is refused Denied `resource_target_view_instance_unconfigured`, the read's own code
// (no instance of the policy inputs is that alias), with no result. Its outcome carries no member
// of a view and none of the readings and capacities the fixture holds; nothing is appended to the
// ledger and no warning reaches the daemon's log; the next request is answered.
#[test]
fn pool_view_t6_an_instance_the_policy_does_not_configure_is_refused_with_no_reading() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let log = Arc::new(DaemonLog::default());
    let host = registered(
        &root,
        &clock,
        &[INSTANCE_A, INSTANCE_B, UNCONFIGURED],
        |config| config.with_daemon_reporter(log.clone()),
    );
    publish_readings(&host);
    let warned = log.warnings.lock().expect("daemon log").len();
    let recorded = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .len();
    let mut client = TestClient::connect(&host);

    let refused = client.send(&client.request(RuntimeOperation::PoolView {
        instance_alias: UNCONFIGURED.to_owned(),
        with_book: false,
    }));
    assert_eq!(
        (refused.state(), refused.outcome().code().as_str()),
        (
            RuntimeReceiptState::Denied,
            "resource_target_view_instance_unconfigured"
        ),
        "{refused:?}"
    );
    assert!(refused.result().is_none(), "{refused:?}");
    carries_no_reading(&refused);
    assert_eq!(
        host.query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events")
            .len(),
        recorded,
        "nothing is appended"
    );
    assert_eq!(
        log.warnings.lock().expect("daemon log").len(),
        warned,
        "no warning reaches the daemon's log"
    );
    let health = client.send(&client.request(RuntimeOperation::Health));
    assert_eq!(health.state(), RuntimeReceiptState::Completed);
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}
