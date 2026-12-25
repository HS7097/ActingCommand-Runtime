// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 16 and 20
//! (`contracts/contained-page-observation.md`, "The offline trial"), this server's half. The server's
//! own code and the operation table this build embeds, with a `serve` child's answer made up: no
//! Runtime, no child process, no clock; the era 2025-11-25, with `structuredContent`.
//!
//! - `us4_the_trial_is_offered_and_its_texts_are_written_to_no_file`: the row `unknown-screen probe`
//!   is an offline read of the authoring module, its tool `ac_unknown_screen_probe` offered and served
//!   by a `serve` child. A success line as long as its command makes one, past what this server
//!   repeats as text, is answered whole in `structuredContent`; nothing is written to the export
//!   directory, where the same line of a row whose line is exported is written.

use crate::after_child;
use crate::budget;
use crate::calls;
use crate::children::Answer;
use crate::look;
use crate::protocol::{Era, LegacyVersion};
use crate::tools::{self, Catalog, Serving};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::budget::Budget;
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::codes::ActingctlCode;
use actingcommand_lab_ops::table::{self, OperationModule, RuntimeNeed};
use serde_json::{Map, Value, json};
use std::path::Path;

const ROW: &str = "unknown-screen probe";
const TOOL: &str = "ac_unknown_screen_probe";
/// The era these calls are answered in: 2025-11-25, with `structuredContent`.
const ERA: Era = Era::Legacy(LegacyVersion::V20251125);
/// The most bytes the command's own line takes (`ANSWER_MAX_BYTES` of actinglab's
/// `unknown_screen_cli`).
const LINE_BYTES: usize = 16 * 1024;

/// A success line of the row, its texts as many as [`LINE_BYTES`] hold.
fn line() -> Exit {
    let mut texts = Vec::new();
    loop {
        let mut members = Map::new();
        members.insert("verdict".to_owned(), json!("positions"));
        members.insert("texts".to_owned(), Value::Array(texts.clone()));
        let exit = cli_line::success(members, &Outcome::new(ActingctlCode::LabOperationCompleted));
        let text = json!({
            "text": format!("a neutral text {:03}", texts.len()),
            "rect": {"x": 1, "y": 2, "width": 3, "height": 4},
            "class": "plain"
        });
        let bytes = exit
            .line
            .as_ref()
            .map_or(usize::MAX, |line| line.to_string().len());
        if bytes + text.to_string().len() + 1 > LINE_BYTES {
            return exit;
        }
        texts.push(text);
    }
}

/// What this server makes of the child's answer `exit` to a call of the row `row`'s tool `tool`,
/// within its budget in [`ERA`] and its export to `exports`.
fn answered(row: &str, tool: &str, exit: Exit, exports: &Path) -> Exit {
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
    let (exit, image) =
        after_child::answered(row, tool, &Map::new(), answer, &answer_budget, &look_image);
    assert!(image.is_none(), "no image");
    exit
}

#[test]
fn us4_the_trial_is_offered_and_its_texts_are_written_to_no_file() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let row = table.operation(ROW).expect("the table has the row");
    assert_eq!(row.module, OperationModule::Authoring);
    assert_eq!(row.runtime, RuntimeNeed::Offline);
    assert!(!row.writes && !row.irreversible, "it reads only");
    assert_eq!(tools::tool_name(row), TOOL);
    assert_eq!(tools::serving(row), Serving::Child);
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    assert!(catalog.offers(TOOL), "the tool is offered");

    let folder = tempfile::tempdir().expect("tempdir");
    let exports = folder.path().join("exports");
    let whole = line().line.expect("the child's line");
    assert!(
        !budget::fits(&whole, ERA),
        "setup: the line is past what is repeated as text"
    );
    let exit = answered(ROW, TOOL, line(), &exports);
    assert_eq!(exit.line.as_ref().ok(), Some(&whole), "answered as it is");
    assert!(!exports.exists(), "nothing is written");
    let result = calls::call_result(&exit, ERA);
    assert_eq!(result["isError"], json!(false), "{result}");
    assert_eq!(result["structuredContent"], whole);

    // Setup: the same line of a row whose line is exported is written there whole.
    let exit = answered(
        "resource regression",
        "ac_resource_regression",
        line(),
        &exports,
    );
    assert_eq!(exit.line.expect("a line")["overflowed"], true);
    assert!(exports.exists(), "written whole");
}
