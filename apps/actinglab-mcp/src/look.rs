// SPDX-License-Identifier: AGPL-3.0-only

//! #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"; `apps/actinglab-mcp/MANUAL.md`): the
//! image of a look, attached to the call's result beside its line.
//!
//! - **Which calls** ([`asked`]): `ac_tap`, `ac_swipe`, `ac_long_tap` and `ac_frame` with `look`
//!   true. Each goes to a `serve` child (`ac_frame` with `look` too, whose image only actinglab
//!   makes; `crate::calls`), which writes the image, a JPEG, into the Lab frame directory and
//!   answers its path in the line's `look.path`.
//! - **The image** ([`image_of`]): that file, read once the child answered. Its bytes never enter
//!   the line: not its `structuredContent`, not its summary text, not an answer written whole to the
//!   export directory; the line is measured against the answer budget without it, and the image
//!   is attached after it, one content block `{type: "image", mimeType: "image/jpeg", data}`
//!   (base64), counted by its own bound alone.
//! - **Its bound**: the start option `--look-image-max-bytes` (default [`DEFAULT_IMAGE_MAX_BYTES`],
//!   200 KiB), which the children carry as [`IMAGE_MAX_BYTES_VARIABLE`] so that an image over it is
//!   encoded once more at half its long edge before it is written. One still over it, or one that
//!   cannot be read, is not attached: the line keeps its path and carries the warning
//!   `mcp_look_image_not_attached` (`path`, `limit_bytes`, `actual_bytes` when its size is known,
//!   the read's failure as its cause otherwise).

use crate::codes::McpCode;
use actingcommand_contract::outcome::{IoOp, Outcome};
use actingcommand_lab_ops::cli_line;
use serde_json::{Map, Value, json};
use std::fs;

/// The image's bound when `--look-image-max-bytes` is not given, and the option's range.
pub(crate) const DEFAULT_IMAGE_MAX_BYTES: u64 = 200 * 1024;
pub(crate) const IMAGE_MAX_BYTES_RANGE: (u64, u64) = (16 * 1024, 16 * 1024 * 1024);
/// The variable this server sets on its `serve` children: the image's bound (actinglab's
/// `look::IMAGE_MAX_BYTES_VARIABLE`).
pub(crate) const IMAGE_MAX_BYTES_VARIABLE: &str = "ACTINGLAB_LOOK_IMAGE_MAX_BYTES";
/// The rows whose call may ask for a look, and the members it reads.
const LOOK_ROWS: [&str; 4] = ["tap", "swipe", "long-tap", "frame"];
const LOOK: &str = "look";
const PATH: &str = "path";
/// The image block's media type.
const MIME_TYPE: &str = "image/jpeg";

/// A look's image: the JPEG's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LookImage {
    pub(crate) jpeg: Vec<u8>,
}

/// Whether a call of the row `row` with `params` asks for a look (`look` true).
pub(crate) fn asked(row: &str, params: &Map<String, Value>) -> bool {
    LOOK_ROWS.contains(&row) && params.get(LOOK) == Some(&Value::Bool(true))
}

/// The image of the child's line `line` of a call that asked for a look: the file its `look.path`
/// names, read whole, when it takes at most `max_bytes`; else the warning
/// `mcp_look_image_not_attached` and no image. `None` for a line that names no image (a refusal, a
/// press that was not sent, a look that could not be taken and says so in `look.failure`).
pub(crate) fn image_of(
    line: &Map<String, Value>,
    max_bytes: u64,
) -> Option<Result<LookImage, Value>> {
    let path = line.get(LOOK)?.get(PATH)?.as_str()?;
    let not_attached = || {
        Outcome::new(McpCode::LookImageNotAttached)
            .path(path)
            .limit_bytes(max_bytes)
    };
    let size = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) => {
            return Some(Err(cli_line::warning(
                &not_attached().caused_by(Outcome::from_io_error(&error, IoOp::Metadata)),
            )));
        }
    };
    if size > max_bytes {
        return Some(Err(cli_line::warning(&not_attached().actual_bytes(size))));
    }
    Some(match fs::read(path) {
        Ok(jpeg) if u64::try_from(jpeg.len()).unwrap_or(u64::MAX) <= max_bytes => {
            Ok(LookImage { jpeg })
        }
        Ok(jpeg) => Err(cli_line::warning(&not_attached().actual_bytes(jpeg.len()))),
        Err(error) => Err(cli_line::warning(
            &not_attached().caused_by(Outcome::from_io_error(&error, IoOp::Read)),
        )),
    })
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
