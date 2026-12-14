// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (the coordinator's ruling P7, its test T5): the Lab's row `pools` answers the view
//! the Runtime answered, as it is; within a caller's budget (MCP's) the answer is cut, its last
//! pools first, the fewest that make it fit, and marked `pools_truncated: true` with `pools_total`
//! still every pool; nothing goes to the caller's export, so the export directory holds no new
//! file, where a read that exports would have written one. Made-up pools and numbers; no Runtime,
//! no device.

use crate::budget::{self, Budget};
use crate::pools::{self, TRUNCATED};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    PoolCapacitySource, PoolReadingSource, PoolView, PoolViewCapacity, PoolViewRow,
};
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;

/// The pool `pool.fixture_<index>`, read from its fact, of constant capacity 100.
fn row(index: usize) -> PoolViewRow {
    PoolViewRow {
        pool: format!("pool.fixture_{index:02}"),
        source: PoolReadingSource::Fact,
        fact_key: Some(format!("resource.fixture_{index:02}")),
        current: Some(i64::try_from(index).expect("a small index")),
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

/// A view of `count` pools, as the Runtime answers it.
fn view(count: usize) -> PoolView {
    PoolView {
        instance_alias: "fixture-instance-a".to_owned(),
        read_at_unix_ms: 1_000_000,
        as_of_ledger_position: 42,
        catalog_hash: Some(format!("sha256:{}", "c".repeat(64))),
        pools: (0..count).map(row).collect(),
        pools_total: u32::try_from(count).expect("a small count"),
    }
}

/// The number of entries in `directory`.
fn files_in(directory: &TempDir) -> usize {
    fs::read_dir(directory.path())
        .expect("the export directory")
        .count()
}

// T5. A view of 40 pools: without a budget (the command line, `serve --stdio`) and within one it
// fits, the answer is the view as answered, member for member. Within a budget of a fifth of it,
// the answer is cut: it fits; it is marked `pools_truncated: true`; `pools_total` is still 40; its
// pools are the view's first ones in their order, the fewest cut (one more would not fit); every
// other member is the view's. The writer the caller gave was never called: its directory holds no
// file, where the reads that export (`budget::exported`) write the same answer there through it.
#[test]
fn pool_view_t5_the_lab_answers_the_view_cuts_it_to_a_budget_and_writes_no_file() {
    let view = view(40);
    let whole = serde_json::to_value(&view).expect("the view encodes");
    assert_eq!(
        pools::within_budget(&view, None).expect("the answer"),
        whole
    );

    let exports = TempDir::new().expect("tempdir");
    let write = |sha256: &str, extension: &str, bytes: &[u8]| -> Result<Value, Outcome> {
        let name = format!("{}.{extension}", sha256.trim_start_matches("sha256:"));
        let path = exports.path().join(name);
        fs::write(&path, bytes).expect("write an export");
        Ok(json!({"path": path.display().to_string(), "sha256": sha256, "size": bytes.len()}))
    };
    let roomy = |answer: &Value| answer.to_string().len() <= 1_000_000;
    let budget = Budget::new(&roomy).with_export(&write);
    assert_eq!(
        pools::within_budget(&view, Some(&budget)).expect("the answer"),
        whole
    );

    let limit = whole.to_string().len() / 5;
    let tight = |answer: &Value| answer.to_string().len() <= limit;
    let budget = Budget::new(&tight).with_export(&write);
    let cut = pools::within_budget(&view, Some(&budget)).expect("the answer");
    assert!(tight(&cut), "{} > {limit}", cut.to_string().len());
    assert_eq!(cut[TRUNCATED], json!(true));
    assert_eq!(cut["pools_total"], json!(40));
    let every = whole["pools"].as_array().expect("the view's pools");
    let kept = cut["pools"].as_array().expect("the answer's pools");
    assert!(
        !kept.is_empty() && kept.len() < every.len(),
        "{}",
        kept.len()
    );
    assert_eq!(kept.as_slice(), &every[..kept.len()]);
    let mut one_more = cut.clone();
    one_more["pools"] = Value::Array(every[..=kept.len()].to_vec());
    assert!(!tight(&one_more), "the fewest pools are cut");
    for member in [
        "instance_alias",
        "read_at_unix_ms",
        "as_of_ledger_position",
        "catalog_hash",
    ] {
        assert_eq!(cut[member], whole[member], "{member}");
    }
    assert_eq!(files_in(&exports), 0, "nothing is written to the export");

    let exported = budget::exported(whole.clone(), &["instance_alias"], Some(&budget))
        .expect("the export a read that exports makes");
    assert!(exported.exported.is_some());
    assert_eq!(files_in(&exports), 1, "the writer writes when it is called");
}
