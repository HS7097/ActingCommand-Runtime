// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-20 on the kept session, item 8 (0.12.183, and its change of
//! 12-20): actinglab's own `frame --out <file>` writes the file it is given, and `--out` naming a
//! folder that exists writes into it as before; `observe --export <dir>` and MCP's export
//! directory are as before.
//! - `frame_out_s0_t1_the_command_line_writes_the_file_it_names`: the frame's bytes go to the
//!   file itself, its folder made first, nothing else left beside it; a file of that name is
//!   replaced; the answer is `{path, sha256, size}`.
//! - `frame_out_s0_t2_a_directory_takes_the_frame_as_before`: into a directory the frame goes as
//!   `<hex>.png`, the answer and the file those of the directory writer.
//! - `frame_out_s0_t3_the_caller_decides_and_the_words_are_unchanged`: a caller without a budget
//!   (actinglab) writes a file, one with a budget (MCP) its directory; the row hands `observe
//!   --export <out>` as before, and a refused line is the same line either way, its developer
//!   text naming a file or a directory.
//! - `frame_out_s0_t4_an_existing_folder_takes_the_frame_as_before`: a caller without a budget
//!   whose `out` is a folder that exists gets the frame in it as `<hex>.png`, its name, bytes and
//!   answer those of the directory writer, nothing else written.
//!
//! Made-up bytes in a temporary folder; no Runtime, no device.

use crate::budget::Budget;
use crate::cli_line::Exit;
use crate::core_ops::{frame_export, handed_words};
use crate::front::Connection;
use crate::material_export;
use crate::observe_export::{self, ExportTo, FILE_USAGE, USAGE};
use crate::table::operation_table;
use serde_json::{Map, Value, json};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// The made-up bytes of a frame.
const FRAME: &[u8] = b"\x89PNG\r\n\x1a\nneutral frame";

/// The frame's digest as the read verified it, and its hex.
fn digest() -> (String, String) {
    let hex = "ab".repeat(32);
    (format!("sha256:{hex}"), hex)
}

/// The names in `folder`, in order.
fn names(folder: &Path) -> Vec<String> {
    let mut names = fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn frame_out_s0_t1_the_command_line_writes_the_file_it_names() {
    let temp = TempDir::new().expect("a temporary folder");
    let folder = temp.path().join("shots");
    let file = folder.join("neutral.png");
    let (sha256, _) = digest();

    let answer = observe_export::written(ExportTo::File, &file, &sha256, "png", FRAME)
        .expect("the file is written");
    assert_eq!(
        answer,
        json!({"path": file.display().to_string(), "sha256": sha256, "size": FRAME.len()})
    );
    assert_eq!(fs::read(&file).expect("the file"), FRAME);
    assert_eq!(
        names(&folder),
        ["neutral.png"],
        "no partial file and no <hex>.png beside it"
    );

    // A file of that name is replaced, as `capture --out` replaces it.
    let other = b"another neutral frame".to_vec();
    observe_export::written(ExportTo::File, &file, &sha256, "png", &other)
        .expect("the file is written again");
    assert_eq!(fs::read(&file).expect("the file"), other);
    assert_eq!(names(&folder), ["neutral.png"]);
}

#[test]
fn frame_out_s0_t4_an_existing_folder_takes_the_frame_as_before() {
    let temp = TempDir::new().expect("a temporary folder");
    let folder = temp.path().join("shots");
    fs::create_dir_all(&folder).expect("the folder");
    let (sha256, hex) = digest();

    // The command line's `--out` names a folder that exists: the frame goes into it as before.
    let answer = observe_export::written(ExportTo::File, &folder, &sha256, "png", FRAME)
        .expect("the frame is written into the folder");
    let file = folder.join(format!("{hex}.png"));
    assert_eq!(
        answer,
        json!({"path": file.display().to_string(), "sha256": sha256, "size": FRAME.len()})
    );
    assert_eq!(fs::read(&file).expect("the file"), FRAME);
    assert_eq!(names(&folder), [format!("{hex}.png")], "no partial file");
    assert_eq!(names(temp.path()), ["shots"], "nothing beside the folder");

    // Name, bytes and answer are the directory writer's, byte for byte.
    let before = observe_export::written(ExportTo::Directory, &folder, &sha256, "png", FRAME)
        .expect("written as before");
    assert_eq!(before.to_string(), answer.to_string());
    assert_eq!(fs::read(&file).expect("the file"), FRAME);
    assert_eq!(names(&folder), [format!("{hex}.png")]);
}

#[test]
fn frame_out_s0_t2_a_directory_takes_the_frame_as_before() {
    let temp = TempDir::new().expect("a temporary folder");
    let exports = temp.path().join("materials");
    let (sha256, hex) = digest();

    let answer = observe_export::written(ExportTo::Directory, &exports, &sha256, "png", FRAME)
        .expect("the frame is written");
    let file = exports.join(format!("{hex}.png"));
    assert_eq!(
        answer,
        json!({"path": file.display().to_string(), "sha256": sha256, "size": FRAME.len()})
    );
    assert_eq!(fs::read(&file).expect("the file"), FRAME);
    // The directory writer's own answer for the same frame, byte for byte.
    let again = material_export::write(&exports, &sha256, "png", FRAME).expect("written again");
    assert_eq!(again.to_string(), answer.to_string());
    assert_eq!(names(&exports), [format!("{hex}.png")]);
}

#[test]
fn frame_out_s0_t3_the_caller_decides_and_the_words_are_unchanged() {
    // actinglab gives no budget; the MCP server gives its own.
    let fits = |_: &Value| true;
    let budget = Budget::new(&fits);
    assert_eq!(frame_export(None), ExportTo::File);
    assert_eq!(frame_export(Some(&budget)), ExportTo::Directory);

    // The row hands `observe --export <out>` as before.
    let table = operation_table().expect("the operation table");
    let frame = table.operation("frame").expect("the frame row");
    let params = Map::from_iter([
        ("instance".to_owned(), json!("neutral.a")),
        ("out".to_owned(), json!("neutral.png")),
    ]);
    let words = handed_words(frame, &params, None, Path::new("state"))
        .expect("the row hands words with out")
        .expect("its words");
    assert_eq!(
        words,
        [
            "observe",
            "--state-root",
            "state",
            "--instance",
            "neutral.a",
            "--export",
            "neutral.png",
        ]
        .map(OsString::from)
    );

    // A refused line is the same line either way; its developer text says what `--out` names.
    let refused = ["observe", "--instance", "neutral.a", "--export"].map(OsString::from);
    let before =
        observe_export::dispatch_on(&refused, Connection::per_call()).expect("observe --export");
    let into_directory =
        observe_export::dispatch_to(&refused, Connection::per_call(), ExportTo::Directory)
            .expect("observe --export");
    let into_file = observe_export::dispatch_to(&refused, Connection::per_call(), ExportTo::File)
        .expect("observe --export");
    for exit in [&into_directory, &into_file] {
        assert_eq!(exit.code, before.code);
        assert_eq!(exit.line, before.line);
    }
    let text = |exit: &Exit| {
        exit.developer
            .as_ref()
            .and_then(|developer| developer.text.clone())
    };
    assert_eq!(text(&before), Some(USAGE.to_owned()));
    assert_eq!(text(&into_directory), Some(USAGE.to_owned()));
    assert_eq!(text(&into_file), Some(FILE_USAGE.to_owned()));
}
