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
//!   neither the text nor `structuredContent` holds that base64 or any 76 characters of it; a call
//!   without `look` attaches nothing.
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
//!   beside `--list-tools` (`conflicting`), and reaches the children's options; the calls that
//!   ask for a look are `ac_tap`, `ac_swipe` and `ac_long_tap` with `look` true (fix round 1, G3:
//!   not `ac_frame`).

use crate::after_child;
use crate::budget;
use crate::calls;
use crate::children::{self, Answer};
use crate::look::{self, LookImage};
use crate::protocol::{Era, LegacyVersion};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::budget::Budget;
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::codes::ActingctlCode;
use serde_json::{Map, Value, json};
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
        after_child::answered("tap", "ac_tap", params, answer, &answer_budget, look_image);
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

    // A call without look attaches nothing, whatever its line says.
    let (result, _) = answered(tap_line(&path, &[]), &params(false), &exports, &look_image);
    assert!(image_blocks(&result).is_empty(), "{result}");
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

    let asked = |row: &str, look: Option<bool>| {
        let mut params = Map::new();
        if let Some(look) = look {
            params.insert("look".to_owned(), json!(look));
        }
        look::asked(row, &params)
    };
    for row in ["tap", "swipe", "long-tap"] {
        assert!(asked(row, Some(true)), "{row} with look");
        assert!(!asked(row, Some(false)), "{row} with look false");
        assert!(!asked(row, None), "{row} without look");
    }
    assert!(!asked("do", Some(true)), "do takes no look");
    // Fix round 1 (G3): nor does frame.
    assert!(!asked("frame", Some(true)), "frame takes no look");
    let image = LookImage {
        jpeg: vec![1, 2, 3],
    };
    let attached = look::attached(
        json!({"content": [{"type": "text", "text": "{}"}]}),
        Some(&image),
    );
    assert_eq!(attached["content"][1]["data"], "AQID", "{attached}");
}
