// SPDX-License-Identifier: AGPL-3.0-only

//! #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"; `apps/actinglab-mcp/MANUAL.md`): the
//! image of a look, attached to the call's result beside its line.
//!
//! - **Which calls** ([`shown`]): `ac_tap`, `ac_swipe` and `ac_long_tap` with `look` true, and
//!   (#517 LOOK-2) every call of `ac_look`, the look without a press. Each goes to a `serve`
//!   child, which writes the image, a JPEG, into the `look` folder of the Lab frame directory and
//!   answers its path in the line's `look.path`. Realtime S5 (the coordinator's rulings of 12-20
//!   on S5, item 7): the image is attached whenever the line names one, whether the call asked for
//!   a look or not: a success line's `look.path` (a press under a realtime takeover answers its
//!   look unasked, `ac_key` among them), and a failure line's `details.look.path` (a press whose
//!   pause fell short, where the image matters most); of the presses, `ac_look` and
//!   `ac_realtime_pause`, `ac_realtime_resume` and `ac_realtime_step`.
//! - **The image** ([`image_of`]): that file, read once the child answered. Fix round 1 (G5):
//!   only a file the child's look wrote is read: its path absolute and, normalized (every link
//!   followed), directly in that folder as this server names it ([`Attach`]), its name the look's
//!   (`look-<13 digits>-<16 hex digits>.jpg`), a file of at most the bound; any other is not read.
//!   Its bytes never enter the line: not its `structuredContent`, not its summary text, not an
//!   answer written whole to the export directory; the line is measured against the answer budget
//!   without it, and the image is attached after it, one content block `{type: "image", mimeType:
//!   "image/jpeg", data}` (base64), counted by its own bound alone.
//! - **Its bound**: the start option `--look-image-max-bytes` (default [`DEFAULT_IMAGE_MAX_BYTES`],
//!   200 KiB), which the children carry as [`IMAGE_MAX_BYTES_VARIABLE`] so that an image over it is
//!   encoded once more at half its long edge before it is written.
//! - **Not attached**: an image still over its bound, one that cannot be read, or (fix round 1,
//!   G5) a path that names no file of the look: the line keeps its path and carries the warning
//!   `mcp_look_image_not_attached` (`path`, `limit_bytes`), with why in its values: `actual_bytes`
//!   over the bound; the failure of the read, or of its normalizing, as its cause; else `argument`
//!   `look.path` and `argument_problem` `not_absolute` (a relative path), `unusable` (not in the
//!   look folder, that folder unknown, or not a file) or `not_recognised` (not the look's name).

use crate::codes::McpCode;
use actingcommand_contract::outcome::{IoOp, Outcome};
use actingcommand_lab_ops::cli_line;
use actingcommand_lab_ops::codes::ArgumentProblem;
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// The image's bound when `--look-image-max-bytes` is not given, and the option's range.
pub(crate) const DEFAULT_IMAGE_MAX_BYTES: u64 = 200 * 1024;
pub(crate) const IMAGE_MAX_BYTES_RANGE: (u64, u64) = (16 * 1024, 16 * 1024 * 1024);
/// The variable this server sets on its `serve` children: the image's bound (actinglab's
/// `look::IMAGE_MAX_BYTES_VARIABLE`).
pub(crate) const IMAGE_MAX_BYTES_VARIABLE: &str = "ACTINGLAB_LOOK_IMAGE_MAX_BYTES";
/// The rows whose line may name a look's image, and the members it reads: the presses, (#517
/// LOOK-2) the row `look`, and (Realtime S5) `key`, `do` (its fix round, item 10) and the three
/// realtime rows, whose lines under a realtime takeover carry a look unasked.
const LOOK_ROWS: [&str; 9] = [
    "tap",
    "swipe",
    "long-tap",
    "look",
    "key",
    "do",
    "realtime pause",
    "realtime resume",
    "realtime step",
];
const LOOK: &str = "look";
const PATH: &str = "path";
/// The member of a failure line that holds its details (Realtime S5: a press's look among them).
const DETAILS: &str = "details";
/// The member a refused path is named by in the warning's `argument`.
const LOOK_PATH: &str = "look.path";
/// The image block's media type.
const MIME_TYPE: &str = "image/jpeg";
/// The names of the look's files, as actinglab writes them (its `look::write_look_file`).
const FILE_PREFIX: &str = "look-";
const FILE_EXTENSION: &str = ".jpg";

/// A look's image: the JPEG's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LookImage {
    pub(crate) jpeg: Vec<u8>,
}

/// What this server attaches a look's image under: the most bytes it may take
/// (`--look-image-max-bytes`), and the folder its file must lie in, the `look` folder of the Lab
/// frame directory ([`Attach::of`]; `None` when it cannot be named).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attach {
    pub(crate) max_bytes: u64,
    pub(crate) directory: Option<PathBuf>,
}

impl Attach {
    /// The bound `max_bytes`, and the folder actinglab writes a look's image into, as it names
    /// it: `look` in the Lab frame directory, `%LOCALAPPDATA%\ActingCommand\actinglab\frames\look`
    /// (`APPDATA` without `LOCALAPPDATA`); the children inherit this server's environment.
    pub(crate) fn of(max_bytes: u64) -> Self {
        let directory = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("APPDATA"))
            .ok()
            .map(|root| {
                PathBuf::from(root)
                    .join("ActingCommand")
                    .join("actinglab")
                    .join("frames")
                    .join(LOOK)
            });
        Self {
            max_bytes,
            directory,
        }
    }
}

/// Realtime S5 (the coordinator's rulings of 12-20 on S5, item 7): the look a child's line of a
/// call of the row `row` names, the line a failure's when `failed` (its exit code not 0): a
/// success line's `look`, a failure line's `details.look`; `None` for a row whose line never names
/// one, and for a line that names none.
pub(crate) fn shown<'l>(
    row: &str,
    line: &'l Map<String, Value>,
    failed: bool,
) -> Option<&'l Value> {
    if !LOOK_ROWS.contains(&row) {
        return None;
    }
    if failed {
        line.get(DETAILS)?.get(LOOK)
    } else {
        line.get(LOOK)
    }
}

/// The image of a look `look` a child's line names ([`shown`]): the file its `path` names, read
/// whole, when it is a file of the look (see the module) that takes at most `attach.max_bytes`;
/// else the warning `mcp_look_image_not_attached` and no image, the file not read. `None` for a
/// look that names no image (a press that was not sent, a look that could not be taken and says so
/// in `look.failure`).
pub(crate) fn image_of(look: &Value, attach: &Attach) -> Option<Result<LookImage, Value>> {
    let path = look.get(PATH)?.as_str()?;
    let not_attached = || {
        Outcome::new(McpCode::LookImageNotAttached)
            .path(path)
            .limit_bytes(attach.max_bytes)
    };
    let refused = |problem: ArgumentProblem| -> Option<Result<LookImage, Value>> {
        Some(Err(cli_line::warning(
            &not_attached().argument(LOOK_PATH).argument_problem(problem),
        )))
    };
    let failed = |error: &std::io::Error, op: IoOp| -> Option<Result<LookImage, Value>> {
        Some(Err(cli_line::warning(
            &not_attached().caused_by(Outcome::from_io_error(error, op)),
        )))
    };
    let given = Path::new(path);
    if !given.is_absolute() {
        return refused(ArgumentProblem::NotAbsolute);
    }
    let file = match fs::canonicalize(given) {
        Ok(file) => file,
        Err(error) => return failed(&error, IoOp::Canonicalize),
    };
    let in_folder = attach
        .directory
        .as_deref()
        .and_then(|directory| fs::canonicalize(directory).ok())
        .is_some_and(|directory| file.parent() == Some(directory.as_path()));
    if !in_folder {
        return refused(ArgumentProblem::Unusable);
    }
    if !file
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(look_file)
    {
        return refused(ArgumentProblem::NotRecognised);
    }
    let size = match fs::metadata(&file) {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        Ok(_) => return refused(ArgumentProblem::Unusable),
        Err(error) => return failed(&error, IoOp::Metadata),
    };
    if size > attach.max_bytes {
        return Some(Err(cli_line::warning(&not_attached().actual_bytes(size))));
    }
    Some(match fs::read(&file) {
        Ok(jpeg) if u64::try_from(jpeg.len()).unwrap_or(u64::MAX) <= attach.max_bytes => {
            Ok(LookImage { jpeg })
        }
        Ok(jpeg) => Err(cli_line::warning(&not_attached().actual_bytes(jpeg.len()))),
        Err(error) => return failed(&error, IoOp::Read),
    })
}

/// Whether `name` is the name of a look's file: `look-<13 digits>-<16 hex digits>.jpg`.
fn look_file(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix(FILE_PREFIX)
        .and_then(|rest| rest.strip_suffix(FILE_EXTENSION))
    else {
        return false;
    };
    let Some((stamp, digest)) = stem.split_once('-') else {
        return false;
    };
    stamp.len() == 13
        && stamp.bytes().all(|byte| byte.is_ascii_digit())
        && digest.len() == 16
        && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The `tools/call` result `result` with `image` attached after its content, one image block.
pub(crate) fn attached(mut result: Value, image: Option<&LookImage>) -> Value {
    let Some(image) = image else {
        return result;
    };
    if let Some(Value::Array(content)) = result.get_mut("content") {
        content.push(json!({
            "type": "image",
            "data": base64(&image.jpeg),
            "mimeType": MIME_TYPE,
        }));
    }
    result
}

/// `bytes` in base64, the standard alphabet with its padding (RFC 4648 §4).
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |group, (index, byte)| {
                group | (u32::from(*byte) << (16 - 8 * index))
            });
        for index in 0..4 {
            if index <= chunk.len() {
                let sextet = (group >> (18 - 6 * index)) & 0x3f;
                text.push(char::from(ALPHABET[sextet as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}
