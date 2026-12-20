// SPDX-License-Identifier: AGPL-3.0-only

//! #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"; `apps/actinglab-mcp/MANUAL.md`): the
//! image of a look is attached to a call's result beside its line, never in it. The server's own
//! code, with a `serve` child's answer made up and its image a file in a temporary folder: no
//! Runtime, no child process, no clock; the era 2025-11-25, with `structuredContent`.
//!
//! - `look_517_base64_is_rfc_4648`: the image's encoding, on the RFC's vectors.
//! - `look_517_one_image_block_beside_the_line_and_never_in_it` (test 4 of the ruling): a child's
//!   success line of `tap` with `look` whose `look.path` names a file within the bound: the result
//!   has exactly one image block, `image/jpeg`, its data the file's bytes in base64, after the text;
//!   neither the text nor `structuredContent` holds that base64 or any 76 characters of it;
//!   (Realtime S5, adapted) a call without `look` whose line names the image attaches it too.
//! - `look_517_an_exported_answer_holds_no_image_bytes` (test 4): the same line made larger than
//!   the 24 KiB budget is written whole to the export directory and answered `{req_id, export,
//!   overflowed: true, look, warnings, outcome}`; the file written holds neither the image's bytes
//!   nor their base64, and the result still attaches the image, one block: its whole base64 is
//!   found once in all the result sends (fix round 1, G6a: no run of 57 of the image's bytes
//!   recurs, so no 76 characters of its base64 recur within the block).
//! - `look_517_an_image_over_its_bound_is_not_attached_and_warned` (test 5, this server's half;
//!   actinglab's half, the image encoded once more at half its edge, is actinglab's
//!   `gate_517_look`): a file over `--look-image-max-bytes` is not attached; the line keeps its
//!   `look.path` and carries the warning `mcp_look_image_not_attached` with `path`,
//!   `actual_bytes` and `limit_bytes`; a file that cannot be read is the same warning with the
//!   read's failure as its cause.
//! - `look_517_a_file_that_is_not_the_looks_is_not_read` (fix round 1, G5): a path that is not
//!   absolute (`not_absolute`), a file of the look's name outside the look folder (`unusable`), a
//!   file in it whose name is not the look's (`not_recognised`), and any file while the look folder
//!   is unknown (`unusable`) are not read: no image, the warning `mcp_look_image_not_attached`
//!   with `argument` `look.path` and its `argument_problem`, the path kept.
//! - `look_517_the_image_bound_is_a_start_option`: `--look-image-max-bytes` defaults to 204800,
//!   takes 16384 to 16777216 (`out_of_range` outside, `wrong_type` for text), is refused twice and
//!   beside `--list-tools` (`conflicting`), and reaches the children's options; (Realtime S5,
//!   adapted) the look whose image is attached is the one a line of a press, `key` or `look` names,
//!   a success's `look` or a failure's `details.look` (fix round 1, G3: never `ac_frame`'s).
//! - `look2_517_ac_look_attaches_its_image_as_a_press_does` (#517 LOOK-2, test 5 of its ruling): a
//!   child's success line of `look` (`{instance, look}`), its call without any `look` member: one
//!   image block after the text, the file's bytes in base64, neither in the text nor in
//!   `structuredContent`; a file over the bound is not attached and warned
//!   (`mcp_look_image_not_attached`, `actual_bytes`), a relative path is not read (`not_absolute`),
//!   each with the path kept; a line over the 24 KiB budget is written whole and keeps its `look`
//!   inline, the file holding none of the image's base64, the image attached once all the same.
//! - `look2_517_ac_look_is_one_tool_and_ac_frame_is_unchanged` (#517 LOOK-2, test 6, this server's
//!   half): the row `look` is the debugging module's, writes, is not irreversible, has the `lab`
//!   entry alone and sends only `ObserveReadonly`, `ReleaseLabPin` and `QueryEvents` (no lease, no
//!   input); its tool `ac_look` is offered, served by a `serve` child, listed with the debugging
//!   module, not read-only and not destructive, and takes exactly `instance` (required),
//!   `look_edge`, `still_ms`, `interval_ms` and `still_max_ms`, integers but the instance; every
//!   call of it asks for a look. The row `frame` is as it was: the core module's, read-only, on
//!   both entries, its parameters `instance` and `out`; `ac_frame` read-only, without `look`, and
//!   no call of it a look.

use crate::after_child;
use crate::budget;
use crate::calls;
use crate::children::{self, Answer};
use crate::look::{self, LookImage};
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
use std::ffi::OsString;
use std::fs;
use std::path::Path;

/// The era these calls are answered in: 2025-11-25, with `structuredContent`.
const ERA: Era = Era::Legacy(LegacyVersion::V20251125);
/// The image's bound of these calls.
const BOUND: u64 = 200 * 1024;

/// A made-up image: bytes no line would hold, 3000 of them. Fix round 1 (G6a): a xorshift
/// sequence, in which no run of 57 bytes (76 characters of base64) recurs (the bytes `(index * 7 +
/// 13) % 251` before repeated every 251 bytes, and the first 76 characters of their base64 every
/// 1004, four times in the one block).
fn image_bytes() -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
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

/// A `tap` with `look` line as a child answers it, its look naming `path`, and `extra` members.
fn tap_line(path: &Path, extra: &[(&str, Value)]) -> Exit {
    let mut members = Map::new();
    members.insert("status".to_owned(), json!("sent"));
    members.insert(
        "input_outcome".to_owned(),
        json!({"input_stage": "committed"}),
    );
    members.insert(
        "look".to_owned(),
        json!({
            "path": path.display().to_string(),
            "bytes": 3000,
            "width": 960,
            "height": 540,
            "device_width": 1280,
            "device_height": 720,
            "scale": 1.3333333333333333,
            "halved": false,
            "still": true,
            "waited_ms": 700,
            "captures": 4,
            "warnings": [],
        }),
    );
    for (name, value) in extra {
        members.insert((*name).to_owned(), value.clone());
    }
    cli_line::success(members, &Outcome::new(ActingctlCode::LabOperationCompleted))
}

/// The call's parameters: the press and, when `asked`, `look`.
fn params(asked: bool) -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("instance".to_owned(), json!("neutral.a"));
    params.insert("x".to_owned(), json!(10));
    params.insert("y".to_owned(), json!(20));
    if asked {
        params.insert("look".to_owned(), json!(true));
    }
    params
}

/// The result of `tap`'s call with `params`, a child having answered `exit`, within this server's
/// budget in [`ERA`] and its export to `exports`, its image attached within `look_image`; and the
/// line.
fn answered(
    exit: Exit,
    params: &Map<String, Value>,
    exports: &Path,
    look_image: &look::Attach,
) -> (Value, Value) {
    answered_by("tap", "ac_tap", exit, params, exports, look_image)
}

/// [`answered`] for a call of the row `row`'s tool `tool` (#517 LOOK-2: `look`'s too).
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
fn look_517_base64_is_rfc_4648() {
    for (bytes, encoded) in [
        (&b""[..], ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
        (&[0xff, 0xfe, 0xfd][..], "//79"),
    ] {
        assert_eq!(look::base64(bytes), encoded, "{bytes:?}");
    }
}

#[test]
fn look_517_one_image_block_beside_the_line_and_never_in_it() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000001-0123456789abcdef.jpg");
    fs::write(&path, image_bytes()).expect("the image");
    let exports = folder.path().join("exports");
    let encoded = look::base64(&image_bytes());
    let look_image = attach(folder.path(), BOUND);

    let (result, line) = answered(tap_line(&path, &[]), &params(true), &exports, &look_image);
    let blocks = image_blocks(&result);
    assert_eq!(blocks.len(), 1, "one image block: {result}");
    assert_eq!(blocks[0]["mimeType"], "image/jpeg", "{result}");
    assert_eq!(
        blocks[0]["data"],
        encoded.as_str(),
        "the file's bytes in base64"
    );
    assert_eq!(
        result["content"][0]["type"], "text",
        "the text comes first: {result}"
    );
    assert_eq!(result["content"].as_array().map(Vec::len), Some(2));
    let text = result["content"][0]["text"].as_str().expect("the text");
    assert!(!holds_any_of(text, &encoded), "the text holds no image");
    let structured = result["structuredContent"].to_string();
    assert!(
        !holds_any_of(&structured, &encoded),
        "structuredContent holds no image"
    );
    assert_eq!(
        result["structuredContent"], line,
        "the line as the child answered it"
    );
    assert_eq!(line["look"]["path"], path.display().to_string());
    assert!(line.get("warnings").is_none(), "no warning: {line}");

    // Realtime S5, adapted (the coordinator's rulings of 12-20 on S5, item 7): a line that names
    // its look's image has it attached whether the call asked for a look or not (a press under a
    // realtime takeover answers its look unasked).
    let (result, _) = answered(tap_line(&path, &[]), &params(false), &exports, &look_image);
    assert_eq!(image_blocks(&result).len(), 1, "{result}");
}

#[test]
fn look_517_an_exported_answer_holds_no_image_bytes() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000002-0123456789abcdef.jpg");
    let bytes = image_bytes();
    fs::write(&path, &bytes).expect("the image");
    let exports = folder.path().join("exports");
    let encoded = look::base64(&bytes);
    let filler = json!("z".repeat(30 * 1024));

    let (result, line) = answered(
        tap_line(&path, &[("filler", filler)]),
        &params(true),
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
    assert!(
        text.contains("filler"),
        "setup: the file is the child's line"
    );
    assert!(
        !holds_any_of(&text, &encoded),
        "the export holds no base64 of the image"
    );
    assert!(
        !file.windows(64).any(|window| window == &bytes[..64]),
        "the export holds no image bytes"
    );
    assert_eq!(
        image_blocks(&result).len(),
        1,
        "the image still attached: {result}"
    );
    // Fix round 1 (G6a): the whole base64 is found, of bytes in which no run of 57 recurs.
    let sent = result.to_string();
    assert_eq!(
        sent.matches(encoded.as_str()).count(),
        1,
        "the image's bytes are sent once, in their block"
    );
    assert!(
        !holds_any_of(&sent.replacen(encoded.as_str(), "", 1), &encoded),
        "and nowhere else"
    );
}

#[test]
fn look_517_an_image_over_its_bound_is_not_attached_and_warned() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000003-0123456789abcdef.jpg");
    fs::write(&path, image_bytes()).expect("the image");
    let exports = folder.path().join("exports");

    let (result, line) = answered(
        tap_line(&path, &[]),
        &params(true),
        &exports,
        &attach(folder.path(), 2_999),
    );
    assert!(
        image_blocks(&result).is_empty(),
        "no image over the bound: {result}"
    );
    assert_eq!(
        line["look"]["path"],
        path.display().to_string(),
        "the path stays"
    );
    let warnings = line["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{line}");
    let warning = &warnings[0]["outcome"];
    assert_eq!(warning["code"], "mcp_look_image_not_attached", "{line}");
    assert_eq!(warning["category"], "warning", "{line}");
    let values = &warning["values"];
    assert_eq!(values["path"], path.display().to_string(), "{line}");
    assert_eq!(values["actual_bytes"], 3000, "{line}");
    assert_eq!(values["limit_bytes"], 2999, "{line}");

    // At the bound it is attached.
    let (result, _) = answered(
        tap_line(&path, &[]),
        &params(true),
        &exports,
        &attach(folder.path(), 3_000),
    );
    assert_eq!(image_blocks(&result).len(), 1, "{result}");

    // A file that cannot be read: the same warning, its cause the read's failure.
    let gone = folder
        .path()
        .join("look-0000000000004-0123456789abcdef.jpg");
    let (result, line) = answered(
        tap_line(&gone, &[]),
        &params(true),
        &exports,
        &attach(folder.path(), BOUND),
    );
    assert!(image_blocks(&result).is_empty(), "{result}");
    let warning = &line["warnings"][0]["outcome"];
    assert_eq!(warning["code"], "mcp_look_image_not_attached", "{line}");
    assert_eq!(
        warning["values"]["path"],
        gone.display().to_string(),
        "{line}"
    );
    assert!(
        warning["causes"]
            .as_array()
            .is_some_and(|causes| !causes.is_empty()),
        "the read's failure is its cause: {warning}"
    );
}

#[test]
fn look_517_a_file_that_is_not_the_looks_is_not_read() {
    let folder = tempfile::tempdir().expect("tempdir");
    let look_folder = folder.path().join("look");
    let elsewhere = folder.path().join("elsewhere");
    fs::create_dir_all(&look_folder).expect("the look folder");
    fs::create_dir_all(&elsewhere).expect("another folder");
    let name = "look-0000000000006-0123456789abcdef.jpg";
    let outside = elsewhere.join(name);
    let misnamed = look_folder.join("notes.jpg");
    let inside = look_folder.join(name);
    for path in [&outside, &misnamed, &inside] {
        fs::write(path, image_bytes()).expect("an image");
    }
    let exports = folder.path().join("exports");
    let known = attach(&look_folder, BOUND);
    let unknown = look::Attach {
        max_bytes: BOUND,
        directory: None,
    };

    for (path, look_image, problem) in [
        (Path::new(name), &known, "not_absolute"),
        (outside.as_path(), &known, "unusable"),
        (misnamed.as_path(), &known, "not_recognised"),
        (inside.as_path(), &unknown, "unusable"),
    ] {
        let (result, line) = answered(tap_line(path, &[]), &params(true), &exports, look_image);
        assert!(
            image_blocks(&result).is_empty(),
            "{}: not read: {result}",
            path.display()
        );
        assert_eq!(
            line["look"]["path"],
            path.display().to_string(),
            "the path stays"
        );
        let warnings = line["warnings"].as_array().expect("warnings");
        assert_eq!(warnings.len(), 1, "{line}");
        let warning = &warnings[0]["outcome"];
        assert_eq!(warning["code"], "mcp_look_image_not_attached", "{line}");
        let values = &warning["values"];
        assert_eq!(values["path"], path.display().to_string(), "{line}");
        assert_eq!(values["argument"], "look.path", "{line}");
        assert_eq!(values["argument_problem"], problem, "{line}");
        assert!(values.get("actual_bytes").is_none(), "{line}");
    }

    // The same file in the look folder it names is read.
    let (result, _) = answered(tap_line(&inside, &[]), &params(true), &exports, &known);
    assert_eq!(image_blocks(&result).len(), 1, "{result}");
}

#[test]
fn look_517_the_image_bound_is_a_start_option() {
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let (_, _, defaults) = crate::parse_every(&words(&[])).expect("no option");
    assert_eq!(defaults.look_image_max_bytes, 204_800);
    assert_eq!(
        children::Options::default().look_image_max_bytes,
        look::DEFAULT_IMAGE_MAX_BYTES
    );
    let (_, _, given) =
        crate::parse_every(&words(&["--look-image-max-bytes", "65536"])).expect("in range");
    assert_eq!(given.look_image_max_bytes, 65_536);
    for (line, problem) in [
        (&["--look-image-max-bytes", "16383"][..], "out_of_range"),
        (&["--look-image-max-bytes", "16777217"][..], "out_of_range"),
        (&["--look-image-max-bytes", "big"][..], "wrong_type"),
        (
            &[
                "--look-image-max-bytes",
                "65536",
                "--look-image-max-bytes",
                "65536",
            ][..],
            "repeated",
        ),
        (
            &["--list-tools", "--look-image-max-bytes", "65536"][..],
            "conflicting",
        ),
    ] {
        let ended = crate::parse_every(&words(line)).expect_err("refused");
        let refused = cli_line::outcome_value(
            &ended.outcome,
            actingcommand_contract::outcome::Detail::Full,
        );
        assert_eq!(
            refused["values"]["argument_problem"], problem,
            "{line:?}: {refused}"
        );
        assert_eq!(
            refused["values"]["argument"], "--look-image-max-bytes",
            "{line:?}: {refused}"
        );
    }

    // Realtime S5, adapted (the coordinator's rulings of 12-20 on S5, item 7): the look whose image
    // is attached is the one the line names, a success's `look` or a failure's `details.look`,
    // on the rows whose lines carry one; never on another row's line.
    let named = |failed: bool| {
        let look = json!({"path": "look-0000000000001-0123456789abcdef.jpg"});
        let mut line = Map::new();
        if failed {
            line.insert("details".to_owned(), json!({"look": look}));
        } else {
            line.insert("look".to_owned(), look);
        }
        line
    };
    // Realtime S5 fix round (item 10): `do --capture` is a press too, its look the same way.
    for row in ["tap", "swipe", "long-tap", "key", "do", "look"] {
        assert!(look::shown(row, &named(false), false).is_some(), "{row}");
        assert!(
            look::shown(row, &named(true), true).is_some(),
            "{row} failed"
        );
        assert!(
            look::shown(row, &named(false), true).is_none(),
            "{row}: a failure's look is in its details"
        );
    }
    // Fix round 1 (G3): never frame, nor observe.
    for row in ["frame", "observe"] {
        assert!(look::shown(row, &named(false), false).is_none(), "{row}");
    }
    let image = LookImage {
        jpeg: vec![1, 2, 3],
    };
    let attached = look::attached(
        json!({"content": [{"type": "text", "text": "{}"}]}),
        Some(&image),
    );
    assert_eq!(attached["content"][1]["data"], "AQID", "{attached}");
}

/// #517 LOOK-2: a line of `look` as a child answers it, `{instance, look}`, its look naming `path`
/// (one capture, untested), and `extra` members.
fn look_line(path: &Path, extra: &[(&str, Value)]) -> Exit {
    let mut members = Map::new();
    members.insert("instance".to_owned(), json!("neutral.a"));
    members.insert(
        "look".to_owned(),
        json!({
            "path": path.display().to_string(),
            "bytes": 3000,
            "width": 960,
            "height": 540,
            "device_width": 1280,
            "device_height": 720,
            "scale": 1.3333333333333333,
            "halved": false,
            "still": null,
            "waited_ms": 0,
            "captures": 1,
            "interval_ms": 200,
            "still_ms": 0,
            "still_max_ms": 3000,
            "warnings": [],
            "frames_released": 1,
        }),
    );
    for (name, value) in extra {
        members.insert((*name).to_owned(), value.clone());
    }
    cli_line::success(members, &Outcome::new(ActingctlCode::LabOperationCompleted))
}

/// #517 LOOK-2: the parameters of a call of `ac_look`: the instance alone, no `look` member.
fn look_params() -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("instance".to_owned(), json!("neutral.a"));
    params
}

/// A place outside any installation root (the listing names its modules, so it is not read).
fn unrooted() -> Result<AuthoringModule, Outcome> {
    Ok(AuthoringModule::Unrooted)
}

#[test]
fn look2_517_ac_look_attaches_its_image_as_a_press_does() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder
        .path()
        .join("look-0000000000007-0123456789abcdef.jpg");
    let bytes = image_bytes();
    fs::write(&path, &bytes).expect("the image");
    let exports = folder.path().join("exports");
    let encoded = look::base64(&bytes);
    let params = look_params();
    let look_of = |exit: Exit, bound: u64| {
        answered_by(
            "look",
            "ac_look",
            exit,
            &params,
            &exports,
            &attach(folder.path(), bound),
        )
    };

    // One image block after the text, never in the line.
    let (result, line) = look_of(look_line(&path, &[]), BOUND);
    let blocks = image_blocks(&result);
    assert_eq!(blocks.len(), 1, "one image block: {result}");
    assert_eq!(blocks[0]["mimeType"], "image/jpeg", "{result}");
    assert_eq!(
        blocks[0]["data"],
        encoded.as_str(),
        "the file's bytes in base64"
    );
    assert_eq!(
        result["content"][0]["type"], "text",
        "the text comes first: {result}"
    );
    let text = result["content"][0]["text"].as_str().expect("the text");
    assert!(!holds_any_of(text, &encoded), "the text holds no image");
    assert!(
        !holds_any_of(&result["structuredContent"].to_string(), &encoded),
        "structuredContent holds no image"
    );
    assert_eq!(
        result["structuredContent"], line,
        "the line as the child answered it"
    );
    assert!(line.get("warnings").is_none(), "no warning: {line}");

    // Over its bound: not attached, warned, the path kept.
    let (result, line) = look_of(look_line(&path, &[]), 2_999);
    assert!(
        image_blocks(&result).is_empty(),
        "no image over the bound: {result}"
    );
    assert_eq!(line["look"]["path"], path.display().to_string(), "{line}");
    let warning = &line["warnings"][0]["outcome"];
    assert_eq!(warning["code"], "mcp_look_image_not_attached", "{line}");
    assert_eq!(warning["values"]["actual_bytes"], 3000, "{line}");
    assert_eq!(warning["values"]["limit_bytes"], 2999, "{line}");

    // A path that is not the look's is not read.
    let relative = Path::new("look-0000000000007-0123456789abcdef.jpg");
    let (result, line) = look_of(look_line(relative, &[]), BOUND);
    assert!(image_blocks(&result).is_empty(), "not read: {result}");
    assert_eq!(line["look"]["path"], relative.display().to_string());
    let warning = &line["warnings"][0]["outcome"];
    assert_eq!(warning["code"], "mcp_look_image_not_attached", "{line}");
    assert_eq!(warning["values"]["argument"], "look.path", "{line}");
    assert_eq!(
        warning["values"]["argument_problem"], "not_absolute",
        "{line}"
    );

    // Over the answer budget: written whole, its look kept inline, the image attached once and
    // never in the file.
    let filler = json!("z".repeat(30 * 1024));
    let (result, line) = look_of(look_line(&path, &[("filler", filler)]), BOUND);
    assert_eq!(line["overflowed"], true, "written whole: {line}");
    assert_eq!(
        line["look"]["path"],
        path.display().to_string(),
        "the look is kept inline: {line}"
    );
    let written = line["export"]["path"].as_str().expect("the export's path");
    let file = fs::read(written).expect("the export");
    let text = String::from_utf8_lossy(&file);
    assert!(
        text.contains("filler"),
        "setup: the file is the child's line"
    );
    assert!(
        !holds_any_of(&text, &encoded),
        "the export holds no base64 of the image"
    );
    assert_eq!(
        image_blocks(&result).len(),
        1,
        "the image still attached: {result}"
    );
    assert_eq!(
        result.to_string().matches(encoded.as_str()).count(),
        1,
        "the image's bytes are sent once, in their block"
    );
}

#[test]
fn look2_517_ac_look_is_one_tool_and_ac_frame_is_unchanged() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let row = table.operation("look").expect("the table has the row look");
    assert_eq!(row.module, OperationModule::Debugging);
    assert!(row.writes, "it releases pins and writes its image");
    assert!(!row.irreversible);
    assert_eq!(row.entries, [Entry::Lab]);
    let requests = row
        .requests
        .iter()
        .map(|kind| table::request_kind_name(*kind))
        .collect::<Vec<_>>();
    assert_eq!(
        requests,
        ["ObserveReadonly", "ReleaseLabPin", "QueryEvents"],
        "only what it sends: no lease, no input"
    );
    assert_eq!(tools::tool_name(row), "ac_look");
    assert_eq!(tools::serving(row), Serving::Child);

    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    assert!(catalog.offers("ac_look"), "the tool is offered");
    let debugging = catalog.listed(&Listing::Named(vec![OperationModule::Debugging]), &unrooted);
    let definition = debugging
        .iter()
        .find(|tool| tool["name"] == "ac_look")
        .expect("ac_look is listed with the debugging module");
    assert_eq!(
        definition["annotations"],
        json!({"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}),
        "{definition}"
    );
    let schema = &definition["inputSchema"];
    let names = schema["properties"]
        .as_object()
        .map(|properties| properties.keys().cloned().collect::<BTreeSet<_>>())
        .unwrap_or_default();
    // #517 SHEET: the row `look` took the two parameters of a sheet, `every_ms` and `frames`,
    // so its tool, whose schema is generated from the row, offers them too.
    assert_eq!(
        names,
        [
            "every_ms",
            "frames",
            "instance",
            "interval_ms",
            "look_edge",
            "still_max_ms",
            "still_ms"
        ]
        .map(str::to_owned)
        .into_iter()
        .collect::<BTreeSet<_>>(),
        "{schema}"
    );
    assert_eq!(schema["required"], json!(["instance"]), "{schema}");
    // #517 SHEET: the sheet's two are integers as the other timings are.
    for name in [
        "look_edge",
        "still_ms",
        "interval_ms",
        "still_max_ms",
        "frames",
        "every_ms",
    ] {
        assert_eq!(
            schema["properties"][name]["type"], "integer",
            "{name}: {schema}"
        );
    }
    // Realtime S5, adapted: the image is the one the line names, as on every row that takes one.
    let mut looked = Map::new();
    looked.insert("look".to_owned(), json!({"path": "look.jpg"}));
    assert!(
        look::shown("look", &looked, false).is_some(),
        "every line of ac_look names its look"
    );

    // `frame` and `ac_frame` as they were.
    let frame = table
        .operation("frame")
        .expect("the table has the row frame");
    assert_eq!(frame.module, OperationModule::Core);
    assert!(!frame.writes, "frame reads only");
    assert_eq!(frame.entries, [Entry::Lab, Entry::Ui]);
    assert_eq!(
        frame
            .params
            .iter()
            .map(|param| param.name.as_str())
            .collect::<Vec<_>>(),
        ["instance", "out"]
    );
    let core = catalog.listed(&Listing::Named(vec![OperationModule::Core]), &unrooted);
    let frame_tool = core
        .iter()
        .find(|tool| tool["name"] == "ac_frame")
        .expect("ac_frame is listed with the core module");
    assert_eq!(
        frame_tool["annotations"]["readOnlyHint"], true,
        "{frame_tool}"
    );
    assert!(
        frame_tool["inputSchema"]["properties"]
            .get("look")
            .is_none(),
        "{frame_tool}"
    );
    assert!(
        look::shown("frame", &looked, false).is_none(),
        "no line of ac_frame names a look"
    );
}
