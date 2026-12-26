// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (the coordinator's ruling P7, its test T5): the Lab's row `pools` answers the view
//! the Runtime answered, as it is; within a caller's budget (MCP's) the answer is cut, its last
//! pools first, the fewest that make it fit, and marked `pools_truncated: true` with `pools_total`
//! still every pool; nothing goes to the caller's export, so the export directory holds no new
//! file, where a read that exports would have written one. Made-up pools and numbers; no Runtime,
//! no device.
//!
//! Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5): the row asks what the
//! application's resource book says only of a Runtime whose manifest declares `runtime-client` 39, on
//! the runtime client's scripted Runtime.

use crate::budget::{self, Budget};
use crate::codes::ActingctlCode;
use crate::front;
use crate::pools::{self, PoolsRead, TRUNCATED};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    PoolBookState, PoolCapacitySource, PoolReadingSource, PoolView, PoolViewBook, PoolViewCapacity,
    PoolViewRow, RuntimeOperation, RuntimeResult,
};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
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
        book: None,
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
        book_in_use: None,
    }
}

/// A read of `view` that has nothing to warn of.
fn read_of(view: PoolView) -> PoolsRead {
    PoolsRead {
        view,
        unlearnt: None,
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
    let read = read_of(view(40));
    let whole = serde_json::to_value(&read.view).expect("the view encodes");
    assert_eq!(
        pools::within_budget(&read, None).expect("the answer"),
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
        pools::within_budget(&read, Some(&budget)).expect("the answer"),
        whole
    );

    let limit = whole.to_string().len() / 5;
    let tight = |answer: &Value| answer.to_string().len() <= limit;
    let budget = Budget::new(&tight).with_export(&write);
    let cut = pools::within_budget(&read, Some(&budget)).expect("the answer");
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

/// The view of two pools a Runtime answers, with the book it was asked for (`asked`) or without.
fn answered(asked: bool) -> PoolView {
    let mut view = view(2);
    if asked {
        view.book_in_use = Some(true);
        view.pools[1].book = Some(PoolViewBook {
            state: PoolBookState::InForce,
            current: Some(4),
            unconfirmed_gain: true,
            base_observed_at_unix_ms: Some(1_000),
            as_of_unix_ms: 2_000,
            runs: Some(3),
            stopped_by: None,
        });
    }
    view
}

// pools_b1. The program root decides how the view is asked. A manifest that declares `runtime-client`
// up to 39: the request carries `with_book`, and the answer is the Runtime's, `book_in_use` and the
// pool's `book` in it. One that declares up to 38, and no manifest in the root: the request is the one
// of before, member for member, and so is the answer, nothing warned of. A manifest that is no JSON,
// and no root found: the request and the view of before too, and the answer says why the book was not
// asked for as its one warning, which a cut to a budget keeps.
#[test]
fn pools_b1_the_book_is_asked_only_of_a_runtime_that_answers_it() {
    let temp = TempDir::new().expect("tempdir");
    let declaring = |max: u64| {
        json!({"interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, max]}
        }})
        .to_string()
    };
    let root = |name: &str, manifest: Option<String>| {
        let root = temp.path().join(name);
        fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
        if let Some(manifest) = manifest {
            fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), manifest)
                .expect("a manifest");
        }
        root
    };
    for (case, root, asks, warned) in [
        ("39", Ok(root("up-to-39", Some(declaring(39)))), true, None),
        ("38", Ok(root("up-to-38", Some(declaring(38)))), false, None),
        ("no manifest", Ok(root("bare", None)), false, None),
        (
            "no JSON",
            Ok(root("no-json", Some("{".to_owned()))),
            false,
            Some("install_build_manifest_unreadable"),
        ),
        (
            "no root",
            Err(Outcome::new(ActingctlCode::InstallRootUnresolved)),
            false,
            Some("install_root_unresolved"),
        ),
    ] {
        let state = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(state.path(), move |_| {
            vec![ScriptedConnection::new().request(move |request| {
                ScriptedAnswer::completed(
                    request,
                    RuntimeResult::PoolViewed {
                        view: Box::new(answered(asks)),
                    },
                )
            })]
        });
        let client = RuntimeClient::connect(front::client_config(state.path()))
            .expect("connect to the scripted Runtime");
        let read = pools::read(&client, "fixture-instance-a", root)
            .unwrap_or_else(|error| panic!("{case}: the view: {error:?}"));
        drop(client);

        let record = runtime.finish();
        assert!(record.unscripted.is_empty(), "{case}");
        let sent = record.connections[0]
            .requests
            .iter()
            .map(|request| request.operation())
            .filter(|operation| matches!(operation, RuntimeOperation::PoolView { .. }))
            .map(|operation| serde_json::to_value(operation).expect("the request encodes"))
            .collect::<Vec<_>>();
        let mut expected =
            json!({"operation": "pool_view", "instance_alias": "fixture-instance-a"});
        if asks {
            expected["with_book"] = json!(true);
        }
        assert_eq!(sent, [expected], "{case}");

        let answer = pools::within_budget(&read, None).expect("the answer");
        let mut view = answer.clone();
        let warnings = view
            .as_object_mut()
            .and_then(|members| members.remove("warnings"));
        assert_eq!(
            view,
            serde_json::to_value(answered(asks)).expect("the view encodes"),
            "{case}"
        );
        let codes = warnings.as_ref().map(|warnings| {
            warnings
                .as_array()
                .expect("a list of warnings")
                .iter()
                .map(|warning| warning["outcome"]["code"].clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(codes, warned.map(|code| vec![json!(code)]), "{case}");

        let limit = answer.to_string().len() - 1;
        let tight = |answer: &Value| answer.to_string().len() <= limit;
        let cut = pools::within_budget(&read, Some(&Budget::new(&tight))).expect("the answer");
        assert!(tight(&cut), "{case}");
        assert_eq!(cut[TRUNCATED], json!(true), "{case}");
        assert_eq!(cut.get("warnings"), warnings.as_ref(), "{case}");
        assert_eq!(cut.get("book_in_use"), answer.get("book_in_use"), "{case}");
    }
}
