// SPDX-License-Identifier: AGPL-3.0-only

// POOL-VIEW (`runtime-client` 23; contracts/runtime-interface.md, "The pools of an application";
// the coordinator's ruling P5, its test T3): the rows of a `PoolView` answer are cut at their byte
// bound, in their order, and its total counts every row, so nothing is dropped unsaid. The pools,
// keys, names and numbers are made up; no Runtime, no clock.

use super::*;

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
    };
    assert!(view.is_well_formed(), "{view:?}");
    assert!(
        u32::try_from(view.pools.len()).expect("a count") < view.pools_total,
        "a cut answer says so"
    );
}
