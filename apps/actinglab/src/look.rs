// SPDX-License-Identifier: AGPL-3.0-only

//! #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"; `contracts/lab-operations.json`, the
//! rows `tap`, `swipe` and `long-tap`): a press and the screen after it in one answer, with a small
//! JPEG of the screen beside it.
//!
//! - **After a press** (`tap`, `swipe`, `long-tap` with `--look`, never with `--record`): the
//!   plain press as without `--look`; once it was sent, the screen after it is taken until it is
//!   still by the recording's own loop with no recording (`actingcommand_lab::look_after`):
//!   `--after-ms` (default 100), `--interval-ms` (200), `--still-ms` (300), `--still-max-ms`
//!   (3000), each in the recording's range. A press that was not sent answers as without
//!   `--look`: nothing is captured and no image is made ([`after_press`]). A press that was sent
//!   always answers it: a look that could not be taken is its `look.failure`.
//! - **The image** ([`image_of`]): the last capture as a JPEG whose long edge is `--look-edge`
//!   (320 to 1280, default 960; a smaller frame keeps its size), quality 75. Under an MCP server
//!   whose children carry [`IMAGE_MAX_BYTES_VARIABLE`], an image over that many bytes is encoded
//!   once more at half its long edge (`halved`). It is written into the `look` folder of the Lab
//!   frame directory, which keeps the newest [`KEPT_FILES`] files this module wrote
//!   ([`write_look_file`], [`prune_look_files`]: fix round 1, G4, a file it cannot remove is
//!   passed over and counted, one another process removed first is no failure); nothing of it
//!   enters the ledger.
//! - **The Lab pins** ([`LookPins`]): every frame a look's call takes releases its Lab pin through
//!   the Runtime, so that its frames take the ordinary retention of frames: each capture of the
//!   look once it was committed, before its frame is read back
//!   (`runtime_capture_backend::capture_runtime_look`), a capture that failed after the Runtime
//!   committed it too (fix round 1, G1), and (fix round 1, G2) the frame a press on an input that
//!   presses only on a frame was sent on, once the press answered ([`press_frame_pins`]). A pin
//!   that could not be released is the warning `look_frame_pin_kept` with `pins_kept`, why each,
//!   in the look's block, in its `failure`'s, and in a press's failure as `details.look`.
//! - **The answer's `look`**: `{path, bytes, width, height, device_width, device_height, scale,
//!   halved, still, waited_ms, captures, after_ms, interval_ms, still_ms, still_max_ms,
//!   frames_released, warnings}` (`scale`: device pixels per image pixel), `pins_kept` with a pin
//!   kept, `prune_error` when the look folder was not pruned, `unfinished` and `stopped_by` when a
//!   capture after the first stopped the loop; `warnings` holds `after_not_still` when the screen
//!   was not still at the bound. A look that could not be taken is `{failure: {code, message},
//!   frames_released, warnings}`, `pins_kept` with a pin kept.
//! - **Without a press** (#517 LOOK-2, the row `look`, [`run_look`]): the same look of an instance
//!   now, nothing pressed, no lease taken: one capture at once, untested (`still` null and
//!   `still_ms` 0, as a press's look with `--still-ms 0` answers), or with `--still-ms` the
//!   screen taken until it is still by the same loop (`--interval-ms` and `--still-max-ms` only
//!   beside it); no `--after-ms`, so its block has no `after_ms`. Its line is `{instance, look}`.
//!   A first capture that could not be taken is the operation's failure, the capture's own error,
//!   with what became of the pins of the call as `details.look`, as a press's failure says them.
//!   Its captures, pins, image and folder are a press's look's ([`look_once`]).
//! - **A sheet** (#517 SHEET, the row `look` with `--frames` or `--every-ms`, [`look_sheet`]):
//!   `--frames` captures (2 to 9, default 6), each starting `--every-ms` after the start of the one
//!   before it (100 to 2000, default 500; at once when that one took longer), the first at once,
//!   at most 10000 ms from the first start to the last; never with `--still-ms`, `--interval-ms`
//!   or `--still-max-ms` (`conflicting`), and `--after-ms` stays a flag `look` does not read. The
//!   captures are a look's (one read each, its pin released at once), laid out in one image
//!   ([`sheet_image`]): three columns of landscape frames, two of portrait ones, as many rows as
//!   they fill, an empty cell black, the image's long edge `--look-edge` (default 1280 here), each
//!   cell's time since the first start written in its top-left corner in the font of the
//!   recording's previews ([`write_time`]). Its block is a look's but the timings of the screen
//!   taken until still (`still`, `interval_ms`, `still_ms`, `still_max_ms`), with `sheet {columns,
//!   rows, cell, frames: [{at_ms, change_milli}]}`. A first capture that fails fails the call as a
//!   look's does; a later one ends the sheet with the frames taken (`unfinished`, `stopped_by`).
//!   Only the sheet's JPEG is written, into the look folder; nothing enters the ledger.
//! - **Under a realtime takeover** (Realtime S5, `crate::realtime`): a battle's screen is never
//!   still, so where the Runtime's judgement paused it the look is made from the last frame the
//!   judgement read ([`frame_look`]: the same image, file and pruning, `still` null, the
//!   judgement's `waited_ms` and `captures`); where it found no battle the look is taken until still
//!   from there on ([`settled_look`], no wait before the first capture,
//!   [`LookRequest::after_judgement`]).

use crate::commands::device_commands::{NOT_A_WHOLE_NUMBER, after_capture_ms, parse_after_ms};
use crate::flag_args::reads::{FlagReads, ReadPart};
use crate::runtime_capture_backend::{self, LabPinTarget, RuntimeCaptureEndpoint};
use crate::{
    CliError, CliOutcome, FlagArgs, GlobalOptions, app_state_root, current_unix_ms, hex_sha256,
    read_user_config, resolve_instance_id, runtime_state_root,
};
use actingcommand_lab::{
    AfterCapture, AttachFrameRequest, CapturedFrame, DIGITS, LabResult, LookTaken,
    RecordFramePorts, look_after, look_warnings,
};
use actingcommand_recognition::Scene;
use actingcommand_recognition::color_digest::{
    ColorDigest, frame_change_digest, frame_change_milli,
};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use serde_json::{Map, Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The switch that asks for a look, and the long edge of its image.
pub(crate) const LOOK: &str = "--look";
pub(crate) const LOOK_EDGE: &str = "--look-edge";
/// The image's long edge: its default and its range (the ruling of #517 LOOK).
const DEFAULT_EDGE: u32 = 960;
const MIN_EDGE: u32 = 320;
const MAX_EDGE: u32 = 1280;
/// The look's defaults after a press (the ruling: 100, 200, 300, 3000).
const AFTER_MS: u64 = 100;
const INTERVAL_MS: u64 = 200;
const STILL_MS: u64 = 300;
const STILL_MAX_MS: u64 = 3_000;
/// The image's JPEG quality, the frame previews' (`lab2_cli::frame`).
const JPEG_QUALITY: u8 = 75;
/// The folder of the images below the Lab frame directory, and how many of its own files it keeps.
const FRAME_DIRECTORY: &str = "frames";
const LOOK_DIRECTORY: &str = "look";
pub(crate) const KEPT_FILES: usize = 200;
/// The names of this module's files: `look-<unix ms, 13 digits>-<16 hex digits>.jpg`.
const FILE_PREFIX: &str = "look-";
const FILE_EXTENSION: &str = ".jpg";
/// The variable an MCP server sets on its `serve` children: the most bytes the image it attaches
/// may take (its start option `--look-image-max-bytes`).
pub(crate) const IMAGE_MAX_BYTES_VARIABLE: &str = "ACTINGLAB_LOOK_IMAGE_MAX_BYTES";
/// The warnings of a look beside the recording's `after_not_still`.
const PIN_KEPT: &str = "look_frame_pin_kept";
const NOT_PRUNED: &str = "look_files_not_pruned";
/// The member of a look's block, or of a press's failure's details, that holds the look.
const LOOK_MEMBER: &str = "look";
/// #517 LOOK-2: the command and row of a look without a press, and the reason a timing of the
/// screen taken until still is refused without `--still-ms`.
pub(crate) const LOOK_COMMAND: &str = "look";
const STILL_ONLY: &str = "still_only";
/// #517 LOOK-2: the member of a press's look's block that a look without a press does not answer
/// (it waits for no press).
const AFTER_MS_MEMBER: &str = "after_ms";
/// #517 SHEET: the two flags of `look` that ask for a sheet: how many frames, and how far apart
/// their starts are.
const FRAMES: &str = "--frames";
const EVERY_MS: &str = "--every-ms";
/// #517 SHEET: how many frames a sheet takes (the ruling: 2 to 9, default 6), how far apart their
/// starts are (100 to 2000 ms, default 500), how long from its first start to its last at most
/// (10000 ms), and its image's long edge when `--look-edge` is not given (1280).
const DEFAULT_FRAMES: u64 = 6;
const MIN_FRAMES: u64 = 2;
const MAX_FRAMES: u64 = 9;
const DEFAULT_EVERY_MS: u64 = 500;
const MIN_EVERY_MS: u64 = 100;
const MAX_EVERY_MS: u64 = 2_000;
const MAX_SPAN_MS: u64 = 10_000;
const SHEET_EDGE: u32 = 1_280;
/// #517 SHEET: the timings of the screen taken until still, which a sheet never takes.
const STILL_TIMINGS: [(&str, &str); 3] = [
    ("--still-ms", "still_ms"),
    ("--interval-ms", "interval_ms"),
    ("--still-max-ms", "still_max_ms"),
];
const CONFLICTING: &str = "conflicting";
/// #517 SHEET: a sheet's columns of landscape frames (as wide as high too), and of portrait ones.
const LANDSCAPE_COLUMNS: u32 = 3;
const PORTRAIT_COLUMNS: u32 = 2;
/// #517 SHEET: a cell's time is at least this part of the cell's height high.
const TIME_HEIGHT_PARTS: u32 = 20;
/// #517 SHEET: a digit of the font (`DIGITS`) is this many font cells across and down; one empty
/// font cell parts two digits and rings the time on its ground.
const GLYPH_COLUMNS: u32 = 3;
const GLYPH_ROWS: u32 = 5;
/// #517 SHEET: a cell's time is light digits on a dark ground.
pub(crate) const TIME_GROUND: [u8; 3] = [0, 0, 0];
pub(crate) const TIME_INK: [u8; 3] = [255, 255, 255];

/// #517 LOOK-2: the read list of `look`, which parses its command line by it before anything else:
/// the image's long edge and the three timings of the screen taken until still; #517 SHEET: and
/// the two flags of a sheet. No positional (its instance is actinglab's global `--instance`); every
/// other flag is refused, `--after-ms`, `--look` and `--record` among them.
pub(crate) const LOOK_READS: FlagReads = FlagReads {
    row: LOOK_COMMAND,
    parts: &[&ReadPart {
        options: &[
            LOOK_EDGE,
            "--still-ms",
            "--interval-ms",
            "--still-max-ms",
            FRAMES,
            EVERY_MS,
        ],
        switches: &[],
        refused: &[],
    }],
    positionals: &[],
};

/// What a look takes: how its screen is taken, the long edge of its image, and the most bytes the
/// image may take before it is encoded once more at half that edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LookRequest {
    pub(crate) after: AfterCapture,
    pub(crate) edge: u32,
    pub(crate) max_bytes: Option<u64>,
}

impl LookRequest {
    /// The look of `tap`, `swipe` or `long-tap` with `--look`, from its flags, checked before
    /// anything is pressed: `None` without `--look`, when `--look-edge` is refused as one taken
    /// with `--look` only (`look_only`; the four flags of the screen after it are the record
    /// gate's). Every value out of its range is `validation_failed` with `details{argument,
    /// reason, value, ...}`, as the recording refuses its own.
    pub(crate) fn of_press(flags: &FlagArgs) -> CliOutcome<Option<Self>> {
        if !flags.bool(LOOK) {
            if flags.optional(LOOK_EDGE).is_some() {
                return Err(look_only("look_edge", LOOK_EDGE));
            }
            return Ok(None);
        }
        let after = AfterCapture {
            after_ms: flags
                .optional("--after-ms")
                .map(|value| parse_after_ms(&value))
                .transpose()?
                .unwrap_or(AFTER_MS),
            interval_ms: Some(
                after_capture_ms(flags, "--interval-ms", "interval_ms")?.unwrap_or(INTERVAL_MS),
            ),
            still_ms: Some(after_capture_ms(flags, "--still-ms", "still_ms")?.unwrap_or(STILL_MS)),
            still_max_ms: after_capture_ms(flags, "--still-max-ms", "still_max_ms")?
                .unwrap_or(STILL_MAX_MS),
        };
        let edge = look_edge(flags)?;
        Self::checked(after, edge).map(Some)
    }

    /// #517 LOOK-2: the look of `look`, from its flags (parsed by [`LOOK_READS`]), checked before
    /// anything is captured: no wait before the first capture (there is no press), and one capture
    /// untested (`still_ms` 0) unless `--still-ms` is given, which takes the screen until it is
    /// still as a press's look does, `--interval-ms` (default 200) and `--still-max-ms` (default
    /// 3000) only beside it (else `validation_failed` with `details{argument, reason:
    /// "still_only"}`). Every value is read and checked as [`Self::of_press`] reads and checks its
    /// own (`wrong_type`, then `range`).
    pub(crate) fn of_look(flags: &FlagArgs) -> CliOutcome<Self> {
        let still_ms = after_capture_ms(flags, "--still-ms", "still_ms")?;
        let interval_ms = after_capture_ms(flags, "--interval-ms", "interval_ms")?;
        let still_max_ms = after_capture_ms(flags, "--still-max-ms", "still_max_ms")?;
        let edge = look_edge(flags)?;
        if still_ms.is_none() {
            if interval_ms.is_some() {
                return Err(still_only("interval_ms", "--interval-ms"));
            }
            if still_max_ms.is_some() {
                return Err(still_only("still_max_ms", "--still-max-ms"));
            }
        }
        let after = AfterCapture {
            after_ms: 0,
            interval_ms: Some(interval_ms.unwrap_or(INTERVAL_MS)),
            still_ms: Some(still_ms.unwrap_or(0)),
            still_max_ms: still_max_ms.unwrap_or(STILL_MAX_MS),
        };
        Self::checked(after, edge)
    }

    /// Realtime S5 (the coordinator's rulings of 12-20 on S5, item 2): the look after a realtime
    /// takeover's judgement found its application out of battle, taken until still from there on:
    /// `asked` (a press's `--look`, whose timings a realtime takeover refuses before the press) with
    /// no wait before its first capture, or without it the press's defaults with none either; its
    /// image's edge and bound as `asked` gives them, else 960 and [`IMAGE_MAX_BYTES_VARIABLE`].
    pub(crate) fn after_judgement(asked: Option<&Self>) -> CliOutcome<Self> {
        match asked {
            Some(asked) => Ok(Self {
                after: AfterCapture {
                    after_ms: 0,
                    ..asked.after
                },
                ..*asked
            }),
            None => Self::checked(
                AfterCapture {
                    after_ms: 0,
                    interval_ms: Some(INTERVAL_MS),
                    still_ms: Some(STILL_MS),
                    still_max_ms: STILL_MAX_MS,
                },
                None,
            ),
        }
    }

    /// `after` checked as the recording checks its own, and the edge `edge` (default 960) in 320
    /// to 1280; the image's bound from [`IMAGE_MAX_BYTES_VARIABLE`] when it is set.
    fn checked(after: AfterCapture, edge: Option<u64>) -> CliOutcome<Self> {
        actingcommand_lab::record_after_capture_check(&after)?;
        let edge = edge_in_range(edge.unwrap_or(u64::from(DEFAULT_EDGE)))?;
        Ok(Self {
            after,
            edge,
            max_bytes: image_max_bytes()?,
        })
    }
}

/// The image's long edge `edge` in 320 to 1280; else `validation_failed` with
/// `details{argument: "look_edge", reason: "range", value, min, max}`.
fn edge_in_range(edge: u64) -> CliOutcome<u32> {
    u32::try_from(edge)
        .ok()
        .filter(|edge| (MIN_EDGE..=MAX_EDGE).contains(edge))
        .ok_or_else(|| {
            CliError::usage(format!(
                "{LOOK_EDGE} (MCP look_edge) must be in {MIN_EDGE}..={MAX_EDGE}, got {edge}"
            ))
            .with_details(json!({
                "argument": "look_edge",
                "reason": "range",
                "value": edge,
                "min": MIN_EDGE,
                "max": MAX_EDGE
            }))
        })
}

/// #517 SHEET: what a sheet takes: how many frames, how far apart their starts are, its image's
/// long edge, and the most bytes the image may take before it is composed once more at half that
/// edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SheetRequest {
    pub(crate) frames: u64,
    pub(crate) every_ms: u64,
    pub(crate) edge: u32,
    pub(crate) max_bytes: Option<u64>,
}

impl SheetRequest {
    /// #517 SHEET: the sheet `look`'s flags (parsed by [`LOOK_READS`]) ask for, checked before
    /// anything is captured: `None` without `--frames` and `--every-ms` (the look is then as
    /// before, [`LookRequest::of_look`]). Each is a whole number (else `wrong_type`); a timing of
    /// the screen taken until still beside them is `conflicting`; `--frames` is in 2 to 9 (default
    /// 6) and `--every-ms` in 100 to 2000 (default 500) and at most 10000 over one less than the
    /// frames (`range`, its `max` and `frames` in the details); `--look-edge` as a look's, default
    /// 1280. Each refusal is `validation_failed` with `details{argument, reason, ...}`.
    pub(crate) fn of_look(flags: &FlagArgs) -> CliOutcome<Option<Self>> {
        let frames = whole_number(flags, FRAMES, "frames")?;
        let every_ms = whole_number(flags, EVERY_MS, "every_ms")?;
        if frames.is_none() && every_ms.is_none() {
            return Ok(None);
        }
        for (flag, argument) in STILL_TIMINGS {
            if flags.optional(flag).is_some() {
                return Err(CliError::usage(format!(
                    "{flag} is not given with {FRAMES} or {EVERY_MS}: a sheet takes its frames at \
                     a fixed pace, never until the screen is still"
                ))
                .with_details(json!({"argument": argument, "reason": CONFLICTING})));
            }
        }
        let frames = frames.unwrap_or(DEFAULT_FRAMES);
        if !(MIN_FRAMES..=MAX_FRAMES).contains(&frames) {
            return Err(CliError::usage(format!(
                "{FRAMES} (MCP frames) must be in {MIN_FRAMES}..={MAX_FRAMES}, got {frames}"
            ))
            .with_details(json!({
                "argument": "frames",
                "reason": "range",
                "value": frames,
                "min": MIN_FRAMES,
                "max": MAX_FRAMES
            })));
        }
        let every_ms = every_ms.unwrap_or(DEFAULT_EVERY_MS);
        let most = (MAX_SPAN_MS / (frames - 1)).min(MAX_EVERY_MS);
        if !(MIN_EVERY_MS..=most).contains(&every_ms) {
            return Err(CliError::usage(format!(
                "{EVERY_MS} (MCP every_ms) must be in {MIN_EVERY_MS}..={most} with {FRAMES} \
                 {frames}, so that a sheet spans at most {MAX_SPAN_MS} ms, got {every_ms}"
            ))
            .with_details(json!({
                "argument": "every_ms",
                "reason": "range",
                "value": every_ms,
                "min": MIN_EVERY_MS,
                "max": most,
                "frames": frames
            })));
        }
        let edge = edge_in_range(look_edge(flags)?.unwrap_or(u64::from(SHEET_EDGE)))?;
        Ok(Some(Self {
            frames,
            every_ms,
            edge,
            max_bytes: image_max_bytes()?,
        }))
    }
}

/// #517 SHEET: `flag` when it is given, a whole number (`argument` its name through MCP); anything
/// else is `validation_failed` with `details{argument, reason: "wrong_type", value}`.
fn whole_number(flags: &FlagArgs, flag: &str, argument: &str) -> CliOutcome<Option<u64>> {
    flags
        .optional(flag)
        .map(|value| {
            value.parse::<u64>().map_err(|_| {
                CliError::usage(format!("{flag} takes a whole number, got {value}")).with_details(
                    json!({
                        "argument": argument,
                        "reason": NOT_A_WHOLE_NUMBER,
                        "value": value
                    }),
                )
            })
        })
        .transpose()
}

/// `--look-edge` when it is given: a whole number of pixels; anything else is `validation_failed`
/// with `details{argument: "look_edge", reason: "wrong_type", value}` (its range is
/// [`LookRequest::checked`]'s).
fn look_edge(flags: &FlagArgs) -> CliOutcome<Option<u64>> {
    flags
        .optional(LOOK_EDGE)
        .map(|value| {
            value.parse::<u64>().map_err(|_| {
                CliError::usage(format!(
                    "{LOOK_EDGE} takes a whole number of pixels, got {value}"
                ))
                .with_details(json!({
                    "argument": "look_edge",
                    "reason": NOT_A_WHOLE_NUMBER,
                    "value": value
                }))
            })
        })
        .transpose()
}

/// `validation_failed` for the flag `flag` given without `--look`, which alone takes it.
fn look_only(argument: &str, flag: &str) -> CliError {
    CliError::usage(format!(
        "{flag} is accepted only with tap, swipe or long-tap --look"
    ))
    .with_details(json!({"argument": argument, "reason": "look_only"}))
}

/// #517 LOOK-2: `validation_failed` for the timing `flag` of `look` given without `--still-ms`,
/// without which `look` takes one frame at once and waits for nothing.
fn still_only(argument: &str, flag: &str) -> CliError {
    CliError::usage(format!(
        "{flag} is accepted only with --still-ms: without it look takes one frame at once"
    ))
    .with_details(json!({"argument": argument, "reason": STILL_ONLY}))
}

/// The image's bound an MCP server gives its children ([`IMAGE_MAX_BYTES_VARIABLE`]): `None`
/// without the variable (the command line attaches no image, so it bounds none); a value that is
/// no whole number of at least one byte is `validation_failed`, before anything is sent.
fn image_max_bytes() -> CliOutcome<Option<u64>> {
    let Some(value) = std::env::var_os(IMAGE_MAX_BYTES_VARIABLE) else {
        return Ok(None);
    };
    value
        .to_str()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|bytes| *bytes > 0)
        .map(Some)
        .ok_or_else(|| {
            CliError::usage(format!(
                "{IMAGE_MAX_BYTES_VARIABLE} must be a whole number of bytes, at least 1"
            ))
            .with_details(json!({"variable": IMAGE_MAX_BYTES_VARIABLE}))
        })
}

/// What became of the Lab pins of the frames a look's call took: how many were released, and why
/// each other one is kept.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LookPins {
    released: u32,
    kept: Vec<String>,
}

impl LookPins {
    /// One frame's pin: released (`Ok`), or kept, and why; `None` when no frame was committed,
    /// so nothing was pinned.
    pub(crate) fn note(&mut self, pin: Option<Result<(), String>>) {
        match pin {
            Some(Ok(())) => self.released += 1,
            Some(Err(why)) => self.kept.push(why),
            None => {}
        }
    }

    /// Whether no frame of the call was pinned.
    pub(crate) fn is_empty(&self) -> bool {
        self.released == 0 && self.kept.is_empty()
    }

    /// The warning a look answers for them: `look_frame_pin_kept` when a pin is kept.
    fn warning(&self) -> Option<&'static str> {
        (!self.kept.is_empty()).then_some(PIN_KEPT)
    }

    /// `look` with their members: `frames_released`, and `pins_kept` when a pin is kept.
    fn onto(&self, look: &mut Value) {
        look["frames_released"] = json!(self.released);
        if !self.kept.is_empty() {
            look["pins_kept"] = json!(self.kept);
        }
    }

    /// The look of a call whose look has no block: `{frames_released, warnings}`, `pins_kept`
    /// with a pin kept. Realtime S5: also a press's whose judgement after it got no answer.
    pub(crate) fn alone(&self) -> Value {
        let mut look = json!({"warnings": self.warning().into_iter().collect::<Vec<_>>()});
        self.onto(&mut look);
        look
    }
}

/// #517 LOOK fix round 1 (G2): the Lab pins of the frames a plain press with `--look` was sent on
/// (`targets`, on an input that presses only on a frame: one, or two when the frame was gone
/// before the press), each released once the press answered, sent or not, on a connection of its
/// own (`runtime_capture_backend::release_lab_pin_on`).
pub(crate) fn press_frame_pins(targets: Vec<LabPinTarget>) -> LookPins {
    let mut pins = LookPins::default();
    if targets.is_empty() {
        return pins;
    }
    let state_root = runtime_state_root();
    for target in targets {
        pins.note(Some(match &state_root {
            Ok(state_root) => runtime_capture_backend::release_lab_pin_on(state_root, target),
            Err(error) => Err(format!("no Runtime to release it: {}", error.message)),
        }));
    }
    pins
}

/// The answer of a press with `--look`: a press that was not sent (`pressed` an error) is answered
/// as it is, and `look` is never called, so nothing is captured and no image is made; fix round 1
/// (G2): with the pins of the frames it was to be sent on (`pins`, [`press_frame_pins`]) as
/// `details.look` when there are any. A press that was sent gets the look's block as its member
/// `look`, its pins counted with the look's own.
pub(crate) fn after_press(
    pressed: CliOutcome<Value>,
    pins: LookPins,
    look: impl FnOnce(LookPins) -> Value,
) -> CliOutcome<Value> {
    let mut answer = match pressed {
        Ok(answer) => answer,
        Err(error) if pins.is_empty() => return Err(error),
        Err(error) => return Err(with_pins(error, &pins)),
    };
    let block = look(pins);
    if let Value::Object(members) = &mut answer {
        members.insert(LOOK_MEMBER.to_owned(), block);
    }
    Ok(answer)
}

/// `error`, a press's failure, with `pins` as `details.look` ([`LookPins::alone`]); object
/// details keep their members, other details move to `details`.
fn with_pins(mut error: CliError, pins: &LookPins) -> CliError {
    let mut details = match error.details.take() {
        Some(Value::Object(details)) => details,
        Some(other) => Map::from_iter([("details".to_owned(), other)]),
        None => Map::new(),
    };
    details.insert(LOOK_MEMBER.to_owned(), pins.alone());
    error.with_details(Value::Object(details))
}

/// The look after a press on the instance of `endpoint` through the Runtime's captures
/// ([`RuntimeLook`]), the press's own frames' pins `pins` beside its captures': its block, or
/// ([`failure`]) its failure when it could not be taken (the press stands; [`settled_look`]).
/// Realtime S5: the press's instance and state root are resolved before the press
/// (`realtime::PressPlace`), so this takes their endpoint; also the look of a realtime row whose
/// judgement found its application out of battle.
pub(crate) fn look_on(
    endpoint: &RuntimeCaptureEndpoint,
    request: &LookRequest,
    pins: LookPins,
) -> Value {
    let mut source = RuntimeLook::new(endpoint);
    settled_look(&mut source, request, pins, look_directory)
}

/// The look after a press through `source`, its screen taken until still as `request` says
/// (`actingcommand_lab::look_after`), `pins` the pins of the call's frames so far, its image
/// written into the folder `directory` names: its block ([`block`]), or ([`failure`]) its failure
/// when it could not be taken (the press stands). Realtime S5: the one path of a press's look,
/// whatever follows the press.
pub(crate) fn settled_look<S: LookSource>(
    source: &mut S,
    request: &LookRequest,
    pins: LookPins,
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> Value {
    let mut frames = LookFrames { source, pins };
    let taken = look_after(&mut frames, &request.after)
        .and_then(|taken| block(&taken, &frames.pins, request, directory));
    taken.unwrap_or_else(|error| failure(&error, &frames.pins))
}

/// Realtime S5 (the coordinator's rulings of 12-20 on S5, items 2 and 7; design 7.2): the look made
/// from one frame a realtime takeover's judgement read, its PNG `png`, in place of a look taken
/// until still (a battle's screen never is): the image made as a look's ([`image_of`], long edge
/// `request.edge`, bound `request.max_bytes`) and written into the folder `directory` names
/// ([`store_image`]: written, then the folder pruned). Its block is a look's but the timings of a
/// screen taken until still: `{path, bytes, width, height, device_width, device_height, scale,
/// halved, still: null, waited_ms, captures, frames_released, warnings}`, `waited_ms` and
/// `captures` the judgement's (`judged`), `pins` those of the press's own frames (its
/// `frames_released`, and `pins_kept` with one kept); `prune_error` as a look's. A frame that
/// cannot be read or an image that cannot be written is the error, which the caller answers as a
/// look's failure ([`failure`]). Nothing of it enters the ledger.
pub(crate) fn frame_look(
    png: &[u8],
    request: &LookRequest,
    judged: (u64, u64),
    pins: &LookPins,
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> CliOutcome<Value> {
    let scene = Scene::from_png(png)
        .map_err(|error| CliError::device(format!("failed to read the look's frame: {error}")))?;
    let image = image_of(&scene, request.edge, request.max_bytes)
        .map_err(|error| CliError::device(format!("failed to encode the look's image: {error}")))?;
    let (path, not_pruned) = store_image(&image.jpeg, directory)?;
    let mut warnings = pins
        .warning()
        .map(str::to_owned)
        .into_iter()
        .collect::<Vec<_>>();
    if not_pruned.is_some() {
        warnings.push(NOT_PRUNED.to_owned());
    }
    let (waited_ms, captures) = judged;
    let mut look = json!({
        "path": path.display().to_string(),
        "bytes": image.jpeg.len(),
        "width": image.width,
        "height": image.height,
        "device_width": scene.width(),
        "device_height": scene.height(),
        "scale": f64::from(scene.width().max(scene.height()))
            / f64::from(image.width.max(image.height)),
        "halved": image.halved,
        "still": Value::Null,
        "waited_ms": waited_ms,
        "captures": captures,
        "warnings": warnings,
    });
    pins.onto(&mut look);
    if let Some(not_pruned) = not_pruned {
        look["prune_error"] = not_pruned;
    }
    Ok(look)
}

/// #517 LOOK-2 (the row `look`): `look`, the look of the instance `--instance` names now, nothing
/// pressed and no lease taken, answered `{instance, look}` ([`look_once`] through the Runtime's
/// captures, [`RuntimeLook`]). Its command line is parsed by [`LOOK_READS`] and its values
/// checked ([`LookRequest::of_look`]) before anything else; a dry run is then refused
/// (`dry_run_unsupported`, `frame` its read-only alternative): a look releases pins and writes its
/// image. A refusal of the Runtime's (another member of a device holding it, say) is answered as
/// the capture answers it, neither retried nor queued. #517 SHEET: with `--frames` or
/// `--every-ms` ([`SheetRequest::of_look`]) the look is a sheet ([`look_sheet`]), answered so too.
pub(crate) fn run_look(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &LOOK_READS)?;
    let asked = match SheetRequest::of_look(&flags)? {
        Some(sheet) => LookAsked::Sheet(sheet),
        None => LookAsked::Once(LookRequest::of_look(&flags)?),
    };
    crate::dry_run_gate::refuse(global, LOOK_COMMAND, Some("frame"), Value::Null)?;
    let config = read_user_config()?;
    let instance = resolve_instance_id(global, &config)?;
    let endpoint = RuntimeCaptureEndpoint::new(instance.clone(), runtime_state_root()?);
    let mut source = RuntimeLook::new(&endpoint);
    let look = match asked {
        LookAsked::Once(request) => look_once(&mut source, &request, look_directory)?,
        LookAsked::Sheet(sheet) => look_sheet(&mut source, &sheet, look_directory)?,
    };
    Ok(json!({"instance": instance, "look": look}))
}

/// #517 SHEET: what a call of `look` asks for: one look (until still with `--still-ms`), or a
/// sheet.
enum LookAsked {
    Once(LookRequest),
    Sheet(SheetRequest),
}

/// #517 LOOK-2: the look of `look` through `source` for `request`, its image written into the
/// folder `directory` names: the block a press's look answers ([`block`]), but `after_ms` (no
/// press, no wait before the first capture). A first capture that could not be taken, or an image
/// that could not be made or written, is the operation's failure, its own error; with the pins of
/// the frames the call took (released or kept, as a press's failure says them, [`with_pins`]) as
/// `details.look` when it took any. A capture after the first that failed ends the loop, the
/// block saying so (`unfinished`, `stopped_by`), as a press's look does.
pub(crate) fn look_once<S: LookSource>(
    source: &mut S,
    request: &LookRequest,
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> CliOutcome<Value> {
    let mut frames = LookFrames {
        source,
        pins: LookPins::default(),
    };
    let looked = look_after(&mut frames, &request.after)
        .and_then(|taken| block(&taken, &frames.pins, request, directory));
    let mut look = match looked {
        Ok(look) => look,
        Err(error) if frames.pins.is_empty() => return Err(error),
        Err(error) => return Err(with_pins(error, &frames.pins)),
    };
    if let Value::Object(members) = &mut look {
        members.shift_remove(AFTER_MS_MEMBER);
    }
    Ok(look)
}

/// `{failure: {code, message}, frames_released, warnings}`: the look's own failure, in place of
/// its block, and (fix round 1, G1) what became of the pins of the frames the call took before it
/// failed, `pins_kept` and the warning `look_frame_pin_kept` with a pin kept.
pub(crate) fn failure(error: &CliError, pins: &LookPins) -> Value {
    let mut look = pins.alone();
    look["failure"] = json!({"code": error.code, "message": error.message});
    look
}

/// #517 LOOK-2: one capture of a look as its source answers it: its frame, or why it could not be
/// taken (the capture's own error); and what became of the Lab pin of the frame it committed:
/// `None` when it committed none (nothing was pinned), else released (`Ok`) or kept, and why.
pub(crate) struct LookShot {
    pub(crate) taken: CliOutcome<CapturedFrame>,
    pub(crate) pin: Option<Result<(), String>>,
}

/// #517 LOOK-2: where the captures of a look come from, and the caller's clock: the Runtime's
/// ([`RuntimeLook`]), or a test's.
pub(crate) trait LookSource {
    /// One capture.
    fn shot(&mut self) -> LookShot;

    /// Waits `duration` on the caller's clock.
    fn wait(&mut self, duration: Duration);

    /// The time on the caller's clock since an origin of its own.
    fn elapsed(&mut self) -> Duration;
}

/// The Runtime's captures of a look and the caller's clock: each capture one `ObserveReadonly`
/// read on the endpoint's instance, its Lab pin released and its frame read back verified
/// (`runtime_capture_backend::capture_runtime_look`).
pub(crate) struct RuntimeLook<'a> {
    endpoint: &'a RuntimeCaptureEndpoint,
    origin: Instant,
}

impl<'a> RuntimeLook<'a> {
    pub(crate) fn new(endpoint: &'a RuntimeCaptureEndpoint) -> Self {
        Self {
            endpoint,
            origin: Instant::now(),
        }
    }
}

impl LookSource for RuntimeLook<'_> {
    fn shot(&mut self) -> LookShot {
        let looked = runtime_capture_backend::capture_runtime_look(self.endpoint);
        let taken = looked
            .taken
            .map_err(|error| CliError::device(error.to_string()))
            .and_then(|frame| {
                let png = frame
                    .frame
                    .png_for_artifact()
                    .map_err(|error| CliError::device(error.to_string()))?;
                Ok(CapturedFrame {
                    frame: AttachFrameRequest {
                        png,
                        source: "lab_capture".to_owned(),
                        runtime_artifact: None,
                        capture_backend: Some(frame.frame.backend_name.as_str().to_owned()),
                        freshness: None,
                    },
                    input_frame: frame.input_frame,
                })
            });
        LookShot {
            taken,
            pin: looked.pin,
        }
    }

    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn elapsed(&mut self) -> Duration {
        self.origin.elapsed()
    }
}

/// The captures of a look through its source and the caller's clock, as `look_after` takes them;
/// what became of every pin of the call ([`LookPins`]), a capture's that failed too.
struct LookFrames<'s, S> {
    source: &'s mut S,
    pins: LookPins,
}

impl<S: LookSource> RecordFramePorts for LookFrames<'_, S> {
    fn wait(&mut self, duration: Duration) {
        self.source.wait(duration);
    }

    fn capture(&mut self) -> LabResult<CapturedFrame> {
        let shot = self.source.shot();
        self.pins.note(shot.pin);
        shot.taken
    }

    fn elapsed(&mut self) -> Duration {
        self.source.elapsed()
    }
}

/// The look's block of what `taken` took for `request`, `pins` what became of the pins of the
/// call: its image made and written into the folder `directory` names ([`image_of`],
/// [`write_look_file`], [`prune_look_files`]) and how its screen was taken.
fn block(
    taken: &LookTaken,
    pins: &LookPins,
    request: &LookRequest,
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> CliOutcome<Value> {
    let scene = Scene::from_png(&taken.png)
        .map_err(|error| CliError::device(format!("failed to read the look's frame: {error}")))?;
    let image = image_of(&scene, request.edge, request.max_bytes)
        .map_err(|error| CliError::device(format!("failed to encode the look's image: {error}")))?;
    let (path, not_pruned) = store_image(&image.jpeg, directory)?;
    let mut warnings = look_warnings(taken);
    warnings.extend(pins.warning().map(str::to_owned));
    if not_pruned.is_some() {
        warnings.push(NOT_PRUNED.to_owned());
    }
    let record = &taken.record;
    let mut look = json!({
        "path": path.display().to_string(),
        "bytes": image.jpeg.len(),
        "width": image.width,
        "height": image.height,
        "device_width": scene.width(),
        "device_height": scene.height(),
        "scale": f64::from(scene.width().max(scene.height()))
            / f64::from(image.width.max(image.height)),
        "halved": image.halved,
        "still": record.still,
        "waited_ms": record.waited_ms,
        "captures": record.captures,
        "after_ms": record.after_ms,
        "interval_ms": record.interval_ms,
        "still_ms": record.still_ms,
        "still_max_ms": record.still_max_ms,
        "warnings": warnings,
    });
    pins.onto(&mut look);
    if let Some(not_pruned) = not_pruned {
        look["prune_error"] = not_pruned;
    }
    if let Some(stopped) = &taken.stopped_by {
        look["unfinished"] = json!(true);
        look["stopped_by"] = json!({"code": stopped.code, "message": stopped.message});
    }
    Ok(look)
}

/// A look's image `jpeg` written into the folder `directory` names ([`write_look_file`]), then the
/// folder pruned to its newest [`KEPT_FILES`] files ([`prune_look_files`]): the image's path, and
/// (fix round 1, G4) what the pruning could not do, `None` when it did all it should: how many
/// files the folder kept beyond its bound and the first failure, or that the folder could not be
/// listed. An image that cannot be written is `lab_frame_export_failed`.
fn store_image(
    jpeg: &[u8],
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> CliOutcome<(PathBuf, Option<Value>)> {
    let directory = directory()?;
    let path = write_look_file(&directory, current_unix_ms(), jpeg).map_err(|error| {
        CliError::new(
            crate::ErrorKind::DeviceInstance,
            crate::codes::ActinglabCode::LabFrameExportFailed.as_str(),
            format!(
                "failed to write the look's image into {}",
                directory.display()
            ),
            &[],
        )
        .with_details(
            json!({"path": directory.display().to_string(), "raw_text": error.to_string()}),
        )
    })?;
    let not_pruned = match prune_look_files(&directory, KEPT_FILES) {
        Ok(pruned) if pruned.not_removed == 0 => None,
        Ok(pruned) => Some(json!({
            "not_removed": pruned.not_removed,
            "message": pruned.first_failure,
        })),
        Err(error) => Some(json!({
            "message": format!("the look folder could not be listed: {error}"),
        })),
    };
    Ok((path, not_pruned))
}

/// #517 SHEET: the sheet of `look` through `source` for `request`, its image written into the
/// folder `directory` names: its frames taken ([`take_sheet`]), laid out in one image
/// ([`sheet_image`]) and answered as a look's block ([`sheet_block`]). A first capture that could
/// not be taken, or an image that could not be made or written, is the operation's failure, its
/// own error, with the pins of the frames the call took as `details.look` when it took any, as
/// [`look_once`] answers it; a later capture that failed ends the sheet, which then holds the
/// frames taken before it (`unfinished`, `stopped_by`).
pub(crate) fn look_sheet<S: LookSource>(
    source: &mut S,
    request: &SheetRequest,
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> CliOutcome<Value> {
    let mut pins = LookPins::default();
    let looked = take_sheet(source, request, &mut pins)
        .and_then(|taken| sheet_block(&taken, &pins, request, directory));
    looked.map_err(|error| {
        if pins.is_empty() {
            error
        } else {
            with_pins(error, &pins)
        }
    })
}

/// #517 SHEET: one frame of a sheet: when its capture started on the caller's clock, and its PNG.
struct SheetFrame {
    start: Duration,
    png: Vec<u8>,
}

/// #517 SHEET: what a sheet took: its frames in order, and the error of the capture after the
/// first that ended it.
struct SheetTaken {
    frames: Vec<SheetFrame>,
    stopped_by: Option<CliError>,
}

/// #517 SHEET: the frames of a sheet through `source`, what became of each capture's pin in
/// `pins`: the first at once, each other `every_ms` after the start of the one before it, or at
/// once when that one took longer, until `frames` were taken. A first capture that fails answers
/// its error; a later one ends the sheet ([`SheetTaken::stopped_by`]). Nothing is tried again.
fn take_sheet<S: LookSource>(
    source: &mut S,
    request: &SheetRequest,
    pins: &mut LookPins,
) -> CliOutcome<SheetTaken> {
    let every = Duration::from_millis(request.every_ms);
    let mut frames: Vec<SheetFrame> = Vec::new();
    let mut stopped_by = None;
    for _ in 0..request.frames {
        if let Some(previous) = frames.last() {
            let now = source.elapsed();
            let next = previous.start + every;
            if next > now {
                source.wait(next - now);
            }
        }
        let start = source.elapsed();
        let shot = source.shot();
        pins.note(shot.pin);
        match shot.taken {
            Ok(captured) => frames.push(SheetFrame {
                start,
                png: captured.frame.png,
            }),
            Err(error) if frames.is_empty() => return Err(error),
            Err(error) => {
                stopped_by = Some(error);
                break;
            }
        }
    }
    Ok(SheetTaken { frames, stopped_by })
}

/// #517 SHEET: the block of the sheet `taken` took for `request`, `pins` what became of the pins
/// of the call: a look's block ([`block`]) but the timings of the screen taken until still (no
/// `still`, `interval_ms`, `still_ms` or `still_max_ms`), its image the sheet's; `device_width`
/// and `device_height` the first frame's, `scale` the device pixels per pixel of a cell,
/// `waited_ms` the last frame's `at_ms`, `captures` the frames in the sheet; and `sheet {columns,
/// rows, cell: [width, height], frames: [{at_ms, change_milli}]}`: each frame's start since the
/// first's, in whole milliseconds, and its change from the frame before it by the Runtime's one
/// frame-change measure (`frame_change_milli`; null for the first).
fn sheet_block(
    taken: &SheetTaken,
    pins: &LookPins,
    request: &SheetRequest,
    directory: impl FnOnce() -> CliOutcome<PathBuf>,
) -> CliOutcome<Value> {
    let scenes = taken
        .frames
        .iter()
        .map(|frame| {
            Scene::from_png(&frame.png).map_err(|error| {
                CliError::device(format!("failed to read the look's frame: {error}"))
            })
        })
        .collect::<CliOutcome<Vec<_>>>()?;
    let Some(first) = scenes.first() else {
        return Err(CliError::device("the sheet took no frame"));
    };
    let changes = changes_milli(&scenes)?;
    let first_start = taken
        .frames
        .first()
        .map_or(Duration::ZERO, |frame| frame.start);
    let at_ms = taken
        .frames
        .iter()
        .map(|frame| whole_ms(frame.start.saturating_sub(first_start)))
        .collect::<Vec<_>>();
    let sheet = sheet_image(&scenes, &at_ms, request.edge, request.max_bytes)
        .map_err(|error| CliError::device(format!("failed to encode the look's image: {error}")))?;
    let (path, not_pruned) = store_image(&sheet.image.jpeg, directory)?;
    let mut warnings = pins
        .warning()
        .map(str::to_owned)
        .into_iter()
        .collect::<Vec<_>>();
    if not_pruned.is_some() {
        warnings.push(NOT_PRUNED.to_owned());
    }
    let layout = &sheet.layout;
    let frames = at_ms
        .iter()
        .zip(&changes)
        .map(|(at_ms, change)| json!({"at_ms": at_ms, "change_milli": change}))
        .collect::<Vec<_>>();
    let mut look = json!({
        "path": path.display().to_string(),
        "bytes": sheet.image.jpeg.len(),
        "width": sheet.image.width,
        "height": sheet.image.height,
        "device_width": first.width(),
        "device_height": first.height(),
        "scale": f64::from(first.width().max(first.height()))
            / f64::from(layout.cell.0.max(layout.cell.1)),
        "halved": sheet.image.halved,
        "waited_ms": at_ms.last().copied().unwrap_or(0),
        "captures": taken.frames.len(),
        "sheet": {
            "columns": layout.columns,
            "rows": layout.rows,
            "cell": [layout.cell.0, layout.cell.1],
            "frames": frames,
        },
        "warnings": warnings,
    });
    pins.onto(&mut look);
    if let Some(not_pruned) = not_pruned {
        look["prune_error"] = not_pruned;
    }
    if let Some(stopped) = &taken.stopped_by {
        look["unfinished"] = json!(true);
        look["stopped_by"] = json!({"code": stopped.code, "message": stopped.message});
    }
    Ok(look)
}

/// #517 SHEET: each frame's change from the frame before it, by the Runtime's one frame-change
/// measure on the whole frame (`frame_change_digest`, `frame_change_milli`, as a look's still test
/// takes it); `None` for the first. A frame the measure cannot read is a device error.
fn changes_milli(scenes: &[Scene]) -> CliOutcome<Vec<Option<u32>>> {
    let unreadable = |error: String| {
        CliError::device(format!(
            "failed to read the frame for the frame-change measure: {error}"
        ))
    };
    let mut changes = Vec::with_capacity(scenes.len());
    let mut previous: Option<ColorDigest> = None;
    for scene in scenes {
        let digest =
            frame_change_digest(scene, None).map_err(|error| unreadable(error.to_string()))?;
        let change = previous
            .as_ref()
            .map(|previous| frame_change_milli(previous, &digest))
            .transpose()
            .map_err(|error| unreadable(error.to_string()))?;
        changes.push(change);
        previous = Some(digest);
    }
    Ok(changes)
}

/// Whole milliseconds of `duration`.
fn whole_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// #517 SHEET: how the frames of a sheet are laid out: its columns and rows, the size of a cell,
/// and the image's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SheetLayout {
    pub(crate) columns: u32,
    pub(crate) rows: u32,
    pub(crate) cell: (u32, u32),
    pub(crate) size: (u32, u32),
}

/// #517 SHEET: the layout of `count` frames whose first is `width` x `height`, in an image whose
/// long edge is at most `edge`: three columns of landscape frames (as wide as high too), two of
/// portrait ones, and as many rows as the frames fill; the image is the size of those columns and
/// rows of whole frames with its long edge at `edge` (a smaller one keeps its size, [`sized`]),
/// and a cell that size over the columns and over the rows, rounded down (what is left at the
/// right or the bottom stays black, as an empty cell does).
pub(crate) fn sheet_layout(width: u32, height: u32, count: u32, edge: u32) -> SheetLayout {
    let columns = if width >= height {
        LANDSCAPE_COLUMNS
    } else {
        PORTRAIT_COLUMNS
    };
    let rows = count.div_ceil(columns).max(1);
    let size = sized(
        width.saturating_mul(columns),
        height.saturating_mul(rows),
        edge,
    );
    SheetLayout {
        columns,
        rows,
        cell: ((size.0 / columns).max(1), (size.1 / rows).max(1)),
        size,
    }
}

/// #517 SHEET: a sheet's image and its layout.
#[derive(Debug)]
pub(crate) struct SheetImage {
    pub(crate) image: LookImage,
    pub(crate) layout: SheetLayout,
}

/// #517 SHEET: the image of the frames `scenes`, each started `at_ms` after the first: a JPEG
/// (quality 75) of them laid out ([`sheet_layout`], by the first frame's size and their count)
/// with its long edge at `edge` and composed ([`compose_sheet`]); when it takes more than
/// `max_bytes`, laid out and composed once more at half that long edge (`halved`), its times
/// written for its smaller cells, which is the image then, whatever it takes.
pub(crate) fn sheet_image(
    scenes: &[Scene],
    at_ms: &[u64],
    edge: u32,
    max_bytes: Option<u64>,
) -> Result<SheetImage, String> {
    let (width, height) = scenes
        .first()
        .map(|scene| (scene.width(), scene.height()))
        .ok_or_else(|| "a sheet of no frame".to_owned())?;
    let count = u32::try_from(scenes.len()).map_err(|_| "too many frames".to_owned())?;
    let composed = |edge: u32| -> Result<(Vec<u8>, SheetLayout), String> {
        let layout = sheet_layout(width, height, count, edge);
        let sheet = compose_sheet(scenes, at_ms, &layout)?;
        Ok((jpeg_of(&sheet)?, layout))
    };
    let (jpeg, layout) = composed(edge)?;
    let over = max_bytes.is_some_and(|max| u64::try_from(jpeg.len()).unwrap_or(u64::MAX) > max);
    let (jpeg, layout, halved) = if over {
        let (jpeg, layout) = composed((layout.size.0.max(layout.size.1) / 2).max(1))?;
        (jpeg, layout, true)
    } else {
        (jpeg, layout, false)
    };
    Ok(SheetImage {
        image: LookImage {
            jpeg,
            width: layout.size.0,
            height: layout.size.1,
            halved,
        },
        layout,
    })
}

/// #517 SHEET: the frames `scenes` laid out as `layout` says, left to right and top to bottom on
/// a black image: each frame of the first frame's size scaled to its cell, any other fitted in its
/// cell keeping its aspect and centred; then its time `at_ms` written in its cell's top-left
/// corner ([`write_time`]). A cell no frame fills stays black.
pub(crate) fn compose_sheet(
    scenes: &[Scene],
    at_ms: &[u64],
    layout: &SheetLayout,
) -> Result<RgbImage, String> {
    let (cell_width, cell_height) = layout.cell;
    let mut sheet = RgbImage::new(layout.size.0, layout.size.1);
    let first = scenes.first().map(|scene| (scene.width(), scene.height()));
    for (index, (scene, at_ms)) in (0_u32..).zip(scenes.iter().zip(at_ms)) {
        let corner = (
            (index % layout.columns) * cell_width,
            (index / layout.columns) * cell_height,
        );
        let frame = RgbImage::from_raw(scene.width(), scene.height(), scene.rgb8_pixels().to_vec())
            .ok_or_else(|| "the frame's pixels do not fill its size".to_owned())?;
        let (width, height) = if first == Some(frame.dimensions()) {
            layout.cell
        } else {
            fitted(frame.dimensions(), layout.cell)
        };
        let frame = if frame.dimensions() == (width, height) {
            frame
        } else {
            imageops::resize(&frame, width, height, FilterType::Triangle)
        };
        let offset = (
            corner.0 + (cell_width - width) / 2,
            corner.1 + (cell_height - height) / 2,
        );
        for (x, y, pixel) in frame.enumerate_pixels() {
            let (x, y) = (offset.0 + x, offset.1 + y);
            if x < sheet.width() && y < sheet.height() {
                sheet.put_pixel(x, y, *pixel);
            }
        }
        write_time(&mut sheet, corner, layout.cell, *at_ms);
    }
    Ok(sheet)
}

/// #517 SHEET: a `size` frame's size in a `cell`, keeping its aspect: as wide as the cell or as
/// high, whichever it reaches first, the other edge rounded to the nearest pixel, at least one.
fn fitted(size: (u32, u32), cell: (u32, u32)) -> (u32, u32) {
    let (width, height) = (u64::from(size.0.max(1)), u64::from(size.1.max(1)));
    let (cell_width, cell_height) = (u64::from(cell.0), u64::from(cell.1));
    if width * cell_height >= height * cell_width {
        let fitted = (height * cell_width + width / 2) / width;
        let fitted = u32::try_from(fitted).unwrap_or(cell.1).clamp(1, cell.1);
        (cell.0, fitted)
    } else {
        let fitted = (width * cell_height + height / 2) / height;
        let fitted = u32::try_from(fitted).unwrap_or(cell.0).clamp(1, cell.0);
        (fitted, cell.1)
    }
}

/// #517 SHEET: how many pixels square a font cell of a cell's time is: the cell's height over a
/// twentieth, over the five font cells of a digit's height, rounded up, at least one, so that the
/// digits are at least a twentieth of the cell high.
pub(crate) fn time_scale(cell_height: u32) -> u32 {
    cell_height.div_ceil(TIME_HEIGHT_PARTS * GLYPH_ROWS).max(1)
}

/// #517 SHEET: `at_ms` written in the top-left corner of the cell at `corner`, of size `cell`, of
/// `sheet`: its decimal digits in the font of the recording's previews (`DIGITS`), light
/// ([`TIME_INK`]) on a dark ground ([`TIME_GROUND`]) one font cell wider all round, one empty font
/// cell between two digits, each font cell [`time_scale`] pixels square. What would leave the
/// cell is not drawn.
fn write_time(sheet: &mut RgbImage, corner: (u32, u32), cell: (u32, u32), at_ms: u64) {
    let scale = time_scale(cell.1);
    let digits = at_ms.to_string();
    let count = u32::try_from(digits.len()).unwrap_or(u32::MAX);
    let ground = (
        count
            .saturating_mul(GLYPH_COLUMNS + 1)
            .saturating_add(1)
            .saturating_mul(scale),
        (GLYPH_ROWS + 2) * scale,
    );
    let area = Area { corner, cell };
    area.fill(sheet, (0, 0), ground, TIME_GROUND);
    for (index, digit) in (0_u32..).zip(digits.bytes()) {
        let Some(glyph) = DIGITS.get(usize::from(digit.wrapping_sub(b'0'))) else {
            continue;
        };
        let left = scale.saturating_add(
            index
                .saturating_mul(GLYPH_COLUMNS + 1)
                .saturating_mul(scale),
        );
        for (row, line) in (0_u32..).zip(glyph.iter()) {
            for (column, mark) in (0_u32..).zip(line.bytes()) {
                if mark == b'#' {
                    let at = (left.saturating_add(column * scale), scale + row * scale);
                    area.fill(sheet, at, (scale, scale), TIME_INK);
                }
            }
        }
    }
}

/// #517 SHEET: the cell a time is written in: its top-left corner on the sheet, and its size.
struct Area {
    corner: (u32, u32),
    cell: (u32, u32),
}

impl Area {
    /// Fills the rectangle of `size` at `at`, from the cell's corner, with `colour`; what would
    /// leave the cell or the sheet is left out.
    fn fill(&self, sheet: &mut RgbImage, at: (u32, u32), size: (u32, u32), colour: [u8; 3]) {
        let right = at.0.saturating_add(size.0).min(self.cell.0);
        let bottom = at.1.saturating_add(size.1).min(self.cell.1);
        for y in at.1..bottom {
            for x in at.0..right {
                let (x, y) = (self.corner.0 + x, self.corner.1 + y);
                if x < sheet.width() && y < sheet.height() {
                    sheet.put_pixel(x, y, Rgb(colour));
                }
            }
        }
    }
}

/// The look's folder: `look` in the Lab frame directory, `%LOCALAPPDATA%\ActingCommand\actinglab\
/// frames\look`. Realtime S5: also the folder of a look made from a judged frame.
pub(crate) fn look_directory() -> CliOutcome<PathBuf> {
    Ok(app_state_root()?.join(FRAME_DIRECTORY).join(LOOK_DIRECTORY))
}

/// A look's image: the JPEG, its size, and whether it was encoded once more at half its long edge.
#[derive(Debug)]
pub(crate) struct LookImage {
    pub(crate) jpeg: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) halved: bool,
}

/// The image of `scene`: a JPEG whose long edge is `edge` (a frame no larger keeps its size, the
/// other edge keeps the aspect), and, when it takes more than `max_bytes`, encoded once more at
/// half that long edge (`halved`), which is the image then, whatever it takes.
pub(crate) fn image_of(
    scene: &Scene,
    edge: u32,
    max_bytes: Option<u64>,
) -> Result<LookImage, String> {
    let (jpeg, width, height) = encoded(scene, edge)?;
    let over = |jpeg: &[u8]| {
        max_bytes.is_some_and(|max| u64::try_from(jpeg.len()).unwrap_or(u64::MAX) > max)
    };
    if !over(&jpeg) {
        return Ok(LookImage {
            jpeg,
            width,
            height,
            halved: false,
        });
    }
    let (jpeg, width, height) = encoded(scene, (width.max(height) / 2).max(1))?;
    Ok(LookImage {
        jpeg,
        width,
        height,
        halved: true,
    })
}

/// `scene` as a JPEG whose long edge is at most `edge`, and its width and height.
fn encoded(scene: &Scene, edge: u32) -> Result<(Vec<u8>, u32, u32), String> {
    let (width, height) = sized(scene.width(), scene.height(), edge);
    let image = RgbImage::from_raw(scene.width(), scene.height(), scene.rgb8_pixels().to_vec())
        .ok_or_else(|| "the frame's pixels do not fill its size".to_owned())?;
    let image = if image.dimensions() == (width, height) {
        image
    } else {
        imageops::resize(&image, width, height, FilterType::Triangle)
    };
    Ok((jpeg_of(&image)?, width, height))
}

/// `image` as a JPEG of quality [`JPEG_QUALITY`].
fn jpeg_of(image: &RgbImage) -> Result<Vec<u8>, String> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(image)
        .map_err(|error| error.to_string())?;
    Ok(jpeg)
}

/// A `width` × `height` frame's size with its long edge at most `edge`, the other edge keeping
/// the aspect, rounded to the nearest pixel and at least one.
fn sized(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= edge || long == 0 {
        return (width, height);
    }
    let scaled = |pixels: u32| {
        let value = (u64::from(pixels) * u64::from(edge) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(value).unwrap_or(edge).max(1)
    };
    (scaled(width), scaled(height))
}

/// `jpeg` written into `directory` as `look-<stamp_ms, 13 digits>-<the first 16 hex digits of its
/// sha256>.jpg`, through a partial file of this process renamed into place, so that the names
/// order the files by the time they were written.
pub(crate) fn write_look_file(
    directory: &Path,
    stamp_ms: u64,
    jpeg: &[u8],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let digest = hex_sha256(jpeg);
    let name = format!(
        "{FILE_PREFIX}{stamp_ms:013}-{}{FILE_EXTENSION}",
        &digest[..16]
    );
    let path = directory.join(&name);
    let partial = directory.join(format!("{name}.{}.part", std::process::id()));
    fs::write(&partial, jpeg)?;
    fs::rename(&partial, &path)?;
    Ok(path)
}

/// Whether `name` is the name of a file [`write_look_file`] writes.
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

/// What [`prune_look_files`] did with the oldest files beyond its bound: how many are gone, how
/// many it could not remove, and the first of those failures.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Pruned {
    pub(crate) removed: usize,
    pub(crate) not_removed: usize,
    pub(crate) first_failure: Option<String>,
}

/// Removes from `directory` the oldest files [`write_look_file`] wrote beyond the newest `keep`,
/// by their names' order; every other file is left as it is ([`prune_look_files_by`]).
pub(crate) fn prune_look_files(directory: &Path, keep: usize) -> std::io::Result<Pruned> {
    prune_look_files_by(directory, keep, remove_look_file)
}

/// One file of the look folder removed.
fn remove_look_file(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path)
}

/// [`prune_look_files`] with each file removed by `remove`. Fix round 1 (G4): a file another
/// process removed first (`NotFound`, while listing or removing) is gone, no failure; a file that
/// cannot be removed is left, counted, the first one's failure kept, and the next one is removed
/// all the same. Only a folder that cannot be listed is an error.
pub(crate) fn prune_look_files_by(
    directory: &Path,
    keep: usize,
    mut remove: impl FnMut(&Path) -> std::io::Result<()>,
) -> std::io::Result<Pruned> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !look_file(&name) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_file() => names.push(name),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    names.sort();
    let excess = names.len().saturating_sub(keep);
    let mut pruned = Pruned::default();
    for name in &names[..excess] {
        match remove(&directory.join(name)) {
            Ok(()) => pruned.removed += 1,
            Err(error) if error.kind() == ErrorKind::NotFound => pruned.removed += 1,
            Err(error) => {
                pruned.not_removed += 1;
                pruned
                    .first_failure
                    .get_or_insert_with(|| format!("{name}: {error}"));
            }
        }
    }
    Ok(pruned)
}
