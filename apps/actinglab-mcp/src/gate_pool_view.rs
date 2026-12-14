// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW fix round 1 (X6; the coordinator's ruling P7: the answer of `pools` is never written
//! to a file), this server's half. The server's own code and the operation table this build
//! embeds, with a `serve` child's answer made up: no Runtime, no child process, no clock; the era
//! 2025-11-25, with `structuredContent`.
//!
//! - `pool_view_x6_pools_is_served_in_this_process_and_takes_no_export`: the row `pools` is the
//!   core module's and reads only; its tool `ac_pools` is offered and served in this process
//!   (`Serving::Core`: `lab_ops::core_ops`, which cuts its answer to this server's budget), never
//!   by a `serve` child; the front gives it no export directory.
//! - `pool_view_x6_a_pools_line_over_the_budget_is_refused_and_never_exported`: should a child ever
//!   answer `pools`, its success line over the 24 KiB budget is answered as it is, not written whole
//!   to the export directory (which stays absent), and the call is refused `output_budget_exceeded`;
//!   the same line of a row whose line is exported (`resource regression`) is written there whole.

use crate::after_child;
use crate::budget;
use crate::calls;
use crate::children::Answer;
use crate::look::{self, LookImage};
use crate::protocol::{Era, LegacyVersion};
use crate::tools::{self, Catalog, Serving};
use actingcommand_contract::codes::ReceiptCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::budget::Budget;
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::table::{self, OperationModule};
use serde_json::{Map, Value, json};
use std::path::Path;

/// The era these calls are answered in: 2025-11-25, with `structuredContent`.
const ERA: Era = Era::Legacy(LegacyVersion::V20251125);
/// The pools of the made-up line: far past the 24 KiB budget.
const POOLS: usize = 400;

/// A success line of `pools` as a child would answer it: a view of [`POOLS`] pools, each read from
/// its fact, beside the read's success code.
fn pools_line() -> Exit {
    let pools = (0..POOLS)
        .map(|index| {
            json!({
                "pool": format!("pool.fixture_{index:03}"),
                "source": "fact",
                "fact_key": format!("resource.fixture_{index:03}"),
                "current": 7,
                "observed_at_unix_ms": 1_000,
                "fresh_until_unix_ms": 61_000,
                "capacity": {"source": "constant", "value": 100}
            })
        })
        .collect::<Vec<_>>();
    let mut members = Map::new();
    members.insert("instance_alias".to_owned(), json!("fixture-instance-a"));
    members.insert("read_at_unix_ms".to_owned(), json!(1_000_000));
    members.insert("as_of_ledger_position".to_owned(), json!(42));
    members.insert("pools".to_owned(), Value::Array(pools));
    members.insert("pools_total".to_owned(), json!(POOLS));
    cli_line::success(members, &Outcome::new(ReceiptCode::PoolViewCompleted))
}

/// The call's parameters: the instance.
fn params() -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("instance".to_owned(), json!("fixture-instance-a"));
    params
}

/// What this server makes of a child's answer `exit` to a call of the row `row`'s tool `tool`,
/// within its budget in [`ERA`] and its export to `exports`.
fn answered(row: &str, tool: &str, exit: Exit, exports: &Path) -> (Exit, Option<LookImage>) {
    let fits = |answer: &Value| budget::fits(answer, ERA);
    let write = |sha256: &str, extension: &str, bytes: &[u8]| {
        budget::write_export(exports, sha256, extension, bytes)
    };
    let answer_budget = Budget::new(&fits).with_export(&write);
    let answer = Answer {
        exit,
        req_id: None,
        answered: true,
    };
    let look_image = look::Attach {
        max_bytes: 200 * 1024,
        directory: None,
    };
    after_child::answered(row, tool, &params(), answer, &answer_budget, &look_image)
}

#[test]
fn pool_view_x6_pools_is_served_in_this_process_and_takes_no_export() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let row = table
        .operation("pools")
        .expect("the table has the row pools");
    assert_eq!(row.module, OperationModule::Core);
    assert!(!row.writes, "pools reads only");
    assert_eq!(tools::tool_name(row), "ac_pools");
    assert!(
        actingcommand_lab_ops::core_ops::serves(row),
        "lab_ops::core_ops serves it"
    );
    assert_eq!(
        tools::serving(row),
        Serving::Core,
        "served in this process, never by a child"
    );
    assert!(
        !tools::takes_export("pools"),
        "the front gives it no export directory"
    );
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    assert!(catalog.offers("ac_pools"), "the tool is offered");
}

#[test]
fn pool_view_x6_a_pools_line_over_the_budget_is_refused_and_never_exported() {
    let folder = tempfile::tempdir().expect("tempdir");
    let exports = folder.path().join("exports");
    let whole = pools_line().line.expect("the child's line");
    assert!(
        !budget::fits(&whole, ERA),
        "setup: the line is past the budget"
    );

    let (exit, image) = answered("pools", "ac_pools", pools_line(), &exports);
    assert!(image.is_none());
    let line = exit.line.clone().expect("a line");
    assert_eq!(line, whole, "answered as the child answered it");
    assert!(line.get("overflowed").is_none(), "not written whole");
    assert!(
        !exports.exists(),
        "nothing is written to the export directory"
    );
    let refused = calls::call_result(&exit, ERA);
    assert_eq!(refused["isError"], json!(true), "{refused}");
    assert_eq!(
        refused["structuredContent"]["outcome"]["code"], "output_budget_exceeded",
        "{refused}"
    );

    // Setup: the same line of a row whose line is exported is written there whole.
    let (exit, _) = answered(
        "resource regression",
        "ac_resource_regression",
        pools_line(),
        &exports,
    );
    let line = exit.line.expect("a line");
    assert_eq!(line["overflowed"], true, "written whole: {line}");
    let written = line["export"]["path"].as_str().expect("the export's path");
    assert!(
        Path::new(written).starts_with(&exports),
        "in the export directory: {written}"
    );
}
