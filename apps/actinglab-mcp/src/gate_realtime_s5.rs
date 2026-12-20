// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S5 (the coordinator's rulings of 12-20 on S5, item 7; `contracts/lab-two-entries.md`
//! §9.3, "After a press" and "The realtime rows"; `apps/actinglab-mcp/MANUAL.md`): the image of a
//! look is attached beside every line that names one, a success's `look` and a failure's
//! `details.look`, whether the call asked for a look or not, and never enters the line or an
//! export. The server's own code, with a `serve` child's answer made up and its image a file in a
//! temporary folder: no Runtime, no child process, no clock; the era 2025-11-25, with
//! `structuredContent`.
//!
//! - `realtime_s5_m1_a_press_under_a_realtime_takeover_attaches_its_look_unasked`: a child's
//!   success line of `key` (which takes no look) carrying `realtime` and `look`: one image block
//!   after the text, the file's bytes in base64, neither in the text nor in `structuredContent`.
//! - `realtime_s5_m2_a_failed_press_attaches_the_look_of_its_details`: a child's failure line of
//!   `tap` (exit 1, the Runtime's code) whose `details.look.path` names the image: `isError` true,
//!   one image block, the line as the child answered it and no base64 in it; a failure whose
//!   details name no look attaches nothing; a file over the bound is not attached, the failure's
//!   warnings saying so.
//! - `realtime_s5_m3_a_realtime_row_over_the_budget_keeps_its_look_inline`: a success line of
//!   `realtime step` over the 24 KiB budget is written whole, keeps its `look` inline, the file
//!   holding none of the image's base64, the image attached once.
//! - `realtime_s5_m4_the_three_rows_are_tools_of_the_debugging_module`: `realtime pause`,
//!   `realtime resume` and `realtime step` are the debugging module's, writing, entry `lab`, their
//!   tools `ac_realtime_pause`, `ac_realtime_resume` and `ac_realtime_step` offered and served by a
//!   `serve` child, taking `instance` (and `ms`, an integer, required, for the step).

use crate::after_child;
use crate::budget;
use crate::calls;
use crate::children::Answer;
use crate::look;
use crate::protocol::{Era, LegacyVersion};
use crate::tools::{self, Catalog, Listing, Serving};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::budget::Budget;
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::codes::ActingctlCode;
use actingcommand_lab_ops::locate::AuthoringModule;
use actingcommand_lab_ops::table::{self, Entry, OperationModule};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// The era these calls are answered in: 2025-11-25, with `structuredContent`.
const ERA: Era = Era::Legacy(LegacyVersion::V20251125);
/// The image's bound of these calls.
const BOUND: u64 = 200 * 1024;

/// A made-up image whose base64 has no run of 76 characters twice (a xorshift sequence).
fn image_bytes() -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    (0..3000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

/// The folder the image files of these calls lie in, as the look folder.
fn attach(folder: &Path, bound: u64) -> look::Attach {
    look::Attach {
        max_bytes: bound,
        directory: Some(folder.to_path_buf()),
    }
}

/// A look's block naming `path`, made from a judged frame.
fn look_block(path: &Path) -> Value {
    json!({
        "path": path.display().to_string(),
        "bytes": 3000,
        "width": 960,
        "height": 540,
        "device_width": 1280,
        "device_height": 720,
        "scale": 1.3333333333333333,
        "halved": false,
        "still": Value::Null,
        "waited_ms": 320,
        "captures": 2,
        "warnings": [],
        "frames_released": 0,
    })
}

/// The `realtime` member of a press's answer.
fn realtime() -> Value {
    json!({"judgement": {
        "press": "pause",
        "verdict": "paused",
        "set_id": "field",
        "operable_while_paused": true,
        "presses": 1,
        "waited_ms": 320,
        "captures": 2,
        "pages": ["battle_paused"],
    }})
}

/// A success line as a child answers it: `members`.
fn success(members: Vec<(&str, Value)>) -> Exit {
    let members = members
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect::<Map<String, Value>>();
    cli_line::success(members, &Outcome::new(ActingctlCode::LabOperationCompleted))
}

/// A failure line as a child answers it, actinglab's own command's: the Runtime's `code`, its
/// message and `details`.
fn failure(code: &str, details: Value) -> Exit {
    let mut members = Map::new();
    members.insert(
        "message".to_owned(),
        json!("the press was sent (never send it again)"),
    );
    members.insert("details".to_owned(), details);
    cli_line::finish(Some(members), &Outcome::relayed(code), false, None)
}

/// The result of a call of the row `row`'s tool `tool` with `params`, a child having answered
/// `exit`, within this server's budget in [`ERA`] and its export to `exports`, its image attached
/// within `look_image`; and the line.
fn answered_by(
    row: &str,
    tool: &str,
    exit: Exit,
    params: &Map<String, Value>,
    exports: &Path,
    look_image: &look::Attach,
) -> (Value, Value) {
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
    let (exit, image) =
        after_child::answered(row, tool, params, answer, &answer_budget, look_image);
    let line = exit.line.clone().expect("a line");
    let finished = calls::finished_with(&exit, image);
    let result = calls::sent(&finished, ERA).expect("the answer fits");
    (result, line)
}

/// The call's parameters: the instance alone (no `look`).
fn params() -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("instance".to_owned(), json!("neutral.a"));
    params
}

/// The image blocks of a result.
fn image_blocks(result: &Value) -> Vec<&Value> {
    result["content"]
        .as_array()
        .expect("content")
        .iter()
        .filter(|block| block["type"] == "image")
        .collect()
}

/// Whether `text` holds any 76 characters of `encoded` (a base64 line's length) in a row.
fn holds_any_of(text: &str, encoded: &str) -> bool {
    let window = 76.min(encoded.len());
    (0..=encoded.len() - window).any(|at| text.contains(&encoded[at..at + window]))
}

#[test]
fn realtime_s5_m1_a_press_under_a_realtime_takeover_attaches_its_look_unasked() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000011-0123456789abcdef.jpg");
    fs::write(&path, image_bytes()).expect("the image");
    let exports = folder.path().join("exports");
    let encoded = look::base64(&image_bytes());
    let line = success(vec![
        ("status", json!("sent")),
        ("action", json!({"type": "key", "key": "4"})),
        ("realtime", realtime()),
        ("look", look_block(&path)),
    ]);

    let (result, line) = answered_by(
        "key",
        "ac_key",
        line,
        &params(),
        &exports,
        &attach(folder.path(), BOUND),
    );
    let blocks = image_blocks(&result);
    assert_eq!(blocks.len(), 1, "one image block: {result}");
    assert_eq!(blocks[0]["mimeType"], "image/jpeg", "{result}");
    assert_eq!(blocks[0]["data"], encoded.as_str(), "the file's bytes");
    assert_eq!(result["content"][0]["type"], "text", "{result}");
    let text = result["content"][0]["text"].as_str().expect("the text");
    assert!(!holds_any_of(text, &encoded), "the text holds no image");
    assert!(
        !holds_any_of(&result["structuredContent"].to_string(), &encoded),
        "structuredContent holds no image"
    );
    assert_eq!(result["structuredContent"], line, "the line as answered");
    assert_eq!(line["realtime"], realtime(), "{line}");
    assert!(line.get("warnings").is_none(), "no warning: {line}");
}

#[test]
fn realtime_s5_m2_a_failed_press_attaches_the_look_of_its_details() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000012-0123456789abcdef.jpg");
    fs::write(&path, image_bytes()).expect("the image");
    let exports = folder.path().join("exports");
    let encoded = look::base64(&image_bytes());
    let details = json!({
        "press": {"status": "sent", "action": {"type": "tap", "x": 10, "y": 20}},
        "press_sent": true,
        "realtime": realtime(),
        "look": look_block(&path),
    });

    let exit = failure("realtime_unconfirmed", details.clone());
    assert_eq!(exit.code, 1, "setup: a failure");
    let (result, line) = answered_by(
        "tap",
        "ac_tap",
        exit,
        &params(),
        &exports,
        &attach(folder.path(), BOUND),
    );
    assert_eq!(result["isError"], true, "{result}");
    let blocks = image_blocks(&result);
    assert_eq!(blocks.len(), 1, "the failure's image: {result}");
    assert_eq!(blocks[0]["data"], encoded.as_str(), "the file's bytes");
    assert_eq!(result["structuredContent"], line, "the line as answered");
    assert!(
        !holds_any_of(&result["structuredContent"].to_string(), &encoded),
        "the line holds no image"
    );
    let text = result["content"][0]["text"].as_str().expect("the text");
    assert!(!holds_any_of(text, &encoded), "the text holds no image");
    assert_eq!(line["outcome"]["code"], "realtime_unconfirmed", "{line}");
    assert_eq!(line["details"], details, "{line}");
    assert!(!exports.exists(), "a failure is never exported");

    // A failure whose details name no look attaches nothing.
    let bare = failure("realtime_unconfirmed", json!({"press_sent": true}));
    let (result, _) = answered_by(
        "tap",
        "ac_tap",
        bare,
        &params(),
        &exports,
        &attach(folder.path(), BOUND),
    );
    assert!(image_blocks(&result).is_empty(), "{result}");

    // Over its bound: not attached, the failure's warnings saying so, the path kept.
    let exit = failure("realtime_not_pressed", details);
    let (result, line) = answered_by(
        "swipe",
        "ac_swipe",
        exit,
        &params(),
        &exports,
        &attach(folder.path(), 2_999),
    );
    assert!(image_blocks(&result).is_empty(), "{result}");
    assert_eq!(
        line["details"]["look"]["path"],
        path.display().to_string(),
        "{line}"
    );
    let warning = &line["warnings"][0]["outcome"];
    assert_eq!(warning["code"], "mcp_look_image_not_attached", "{line}");
    assert_eq!(warning["values"]["actual_bytes"], 3000, "{line}");
}

#[test]
fn realtime_s5_m3_a_realtime_row_over_the_budget_keeps_its_look_inline() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000013-0123456789abcdef.jpg");
    let bytes = image_bytes();
    fs::write(&path, &bytes).expect("the image");
    let exports = folder.path().join("exports");
    let encoded = look::base64(&bytes);
    let line = success(vec![
        ("instance", json!("neutral.a")),
        ("realtime", realtime()),
        ("look", look_block(&path)),
        ("filler", json!("z".repeat(30 * 1024))),
    ]);
    let mut params = params();
    params.insert("ms".to_owned(), json!(500));

    let (result, line) = answered_by(
        "realtime step",
        "ac_realtime_step",
        line,
        &params,
        &exports,
        &attach(folder.path(), BOUND),
    );
    assert_eq!(line["overflowed"], true, "written whole: {line}");
    assert_eq!(
        line["look"]["path"],
        path.display().to_string(),
        "the look is kept inline: {line}"
    );
    let written = line["export"]["path"].as_str().expect("the export's path");
    let file = fs::read(written).expect("the export");
    let text = String::from_utf8_lossy(&file);
    assert!(text.contains("filler"), "setup: the file is the line");
    assert!(
        !holds_any_of(&text, &encoded),
        "the export holds no base64 of the image"
    );
    assert_eq!(image_blocks(&result).len(), 1, "{result}");
    assert_eq!(
        result.to_string().matches(encoded.as_str()).count(),
        1,
        "the image's bytes are sent once, in their block"
    );
}

/// A place outside any installation root (the listing names its modules, so it is not read).
fn unrooted() -> Result<AuthoringModule, Outcome> {
    Ok(AuthoringModule::Unrooted)
}

#[test]
fn realtime_s5_m4_the_three_rows_are_tools_of_the_debugging_module() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    let debugging = catalog.listed(&Listing::Named(vec![OperationModule::Debugging]), &unrooted);
    for (name, tool, expected) in [
        ("realtime pause", "ac_realtime_pause", &["instance"][..]),
        ("realtime resume", "ac_realtime_resume", &["instance"][..]),
        ("realtime step", "ac_realtime_step", &["instance", "ms"][..]),
    ] {
        let row = table
            .operation(name)
            .unwrap_or_else(|| panic!("the row {name}"));
        assert_eq!(row.module, OperationModule::Debugging, "{name}");
        assert!(row.writes, "{name} may press");
        assert!(!row.irreversible, "{name}");
        assert_eq!(row.entries, [Entry::Lab], "{name}");
        assert_eq!(tools::tool_name(row), tool);
        assert_eq!(tools::serving(row), Serving::Child, "{name}");
        assert!(catalog.offers(tool), "{tool} is offered");
        let definition = debugging
            .iter()
            .find(|listed| listed["name"] == tool)
            .unwrap_or_else(|| panic!("{tool} is listed with the debugging module"));
        let schema = &definition["inputSchema"];
        let names = schema["properties"]
            .as_object()
            .map(|properties| properties.keys().cloned().collect::<BTreeSet<_>>())
            .unwrap_or_default();
        assert_eq!(
            names,
            expected
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<BTreeSet<_>>(),
            "{schema}"
        );
        let mut required = schema["required"]
            .as_array()
            .expect("required")
            .iter()
            .map(|name| name.as_str().expect("a name").to_owned())
            .collect::<Vec<_>>();
        required.sort();
        assert_eq!(required, expected, "{schema}");
    }
    let step = debugging
        .iter()
        .find(|listed| listed["name"] == "ac_realtime_step")
        .expect("ac_realtime_step");
    assert_eq!(
        step["inputSchema"]["properties"]["ms"]["type"], "integer",
        "{step}"
    );
}
