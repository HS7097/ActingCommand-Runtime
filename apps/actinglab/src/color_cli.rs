// SPDX-License-Identifier: AGPL-3.0-only

//! `actinglab color probe` (`contracts/actinglab-capabilities.md`, "Colors of an area"), the operation
//! table's row `color probe` (MCP `ac_color_probe`), offline: what the colors of one rectangle are on
//! saved frames, so that an author sets a threshold from numbers. Its command line is parsed by its
//! read list ([`COLOR_PROBE_READS`]); the frames are measured by the Lab
//! (`actingcommand_lab::probe_colors`), which refuses what cannot be asked before it reads one. No
//! package is read, and nothing is captured, pressed, sent, recorded or written.

use super::lab2_cli::refuse_repeated_options;
use super::offline_rule::whole;
use super::{CliError, CliOutcome, FlagArgs};
use crate::flag_args::reads::{FlagReads, ReadPart};
use actingcommand_lab::{
    COLOR_PROBE_DEFAULT_TOLERANCE, ColorProbeRequest, LAYOUT_BOXES_FRAME_SIDE_RANGE_PX,
    probe_colors,
};
use actingcommand_recognition::Rect;
use actingcommand_recognition::color_area::MAX_NEAR_TOLERANCE;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The command's words, its row's name.
const PROBE: &str = "color probe";
/// The options of the saved frames, each once per frame.
const SCENE_FLAG: &str = "--scene";
const POS_FLAG: &str = "--pos";
const NEG_FLAG: &str = "--neg";
const RECT_FLAG: &str = "--rect";
const AGAINST_FLAG: &str = "--against";
/// The option of a color, once per color.
const COLOR_FLAG: &str = "--color";
const TOLERANCE_FLAG: &str = "--tolerance";
const BASE_WIDTH_FLAG: &str = "--base-width-px";
const BASE_HEIGHT_FLAG: &str = "--base-height-px";

/// The flags `color probe` reads; it takes no positional word.
pub(super) const COLOR_PROBE_READS: FlagReads = FlagReads {
    row: PROBE,
    parts: &[&ReadPart {
        options: &[
            SCENE_FLAG,
            POS_FLAG,
            NEG_FLAG,
            RECT_FLAG,
            AGAINST_FLAG,
            COLOR_FLAG,
            TOLERANCE_FLAG,
            BASE_WIDTH_FLAG,
            BASE_HEIGHT_FLAG,
        ],
        switches: &[],
        refused: &[],
    }],
    positionals: &[],
};

/// actinglab's `color <subcommand>`: `probe`.
pub(super) fn run_color(subcommand: &str, args: &[String]) -> CliOutcome<Value> {
    match subcommand {
        "probe" => probe(args),
        other => Err(CliError::usage(format!(
            "unknown actinglab command: color {other}"
        ))),
    }
}

/// `color probe (--scene <png>... | --pos <png>... --neg <png>...) --rect <x,y,width,height>
/// [--against <x,y,width,height>] [--color <r,g,b>]... [--tolerance <n>] [--base-width-px <n>
/// --base-height-px <n>]`: the frames and the colors each once per frame and color, every other option
/// once. The groups may be given beside `--scene`.
fn probe(args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &COLOR_PROBE_READS)?;
    refuse_repeated_options(&flags, PROBE, &[SCENE_FLAG, POS_FLAG, NEG_FLAG, COLOR_FLAG])?;
    let rect = rectangle(&flags, RECT_FLAG)?.ok_or_else(|| {
        refused(
            RECT_FLAG,
            "required",
            format!("{PROBE} measures one rectangle: {RECT_FLAG} <x,y,width,height>"),
        )
    })?;
    let answer = probe_colors(&ColorProbeRequest {
        scene: saved_frames(&flags, SCENE_FLAG)?,
        pos: saved_frames(&flags, POS_FLAG)?,
        neg: saved_frames(&flags, NEG_FLAG)?,
        rect,
        against: rectangle(&flags, AGAINST_FLAG)?,
        colors: colors(&flags)?,
        tolerance: tolerance(&flags)?,
        base: base(&flags)?,
    })?;
    serde_json::to_value(answer)
        .map_err(|error| CliError::device(format!("failed to serialize the colors: {error}")))
}

/// The saved frames `flag` names, in the order given; one written without its value is
/// `value_missing`.
fn saved_frames(flags: &FlagArgs, flag: &str) -> CliOutcome<Vec<PathBuf>> {
    flags
        .values(flag)
        .into_iter()
        .map(|value| {
            if value.is_empty() || value == "true" {
                return Err(refused(
                    flag,
                    "value_missing",
                    format!("{flag} names a saved frame, a PNG"),
                ));
            }
            Ok(PathBuf::from(value))
        })
        .collect()
}

/// The rectangle `flag` gives, `x,y,width,height` in whole pixels; none without it.
fn rectangle(flags: &FlagArgs, flag: &str) -> CliOutcome<Option<Rect>> {
    let Some(text) = flags.optional(flag) else {
        return Ok(None);
    };
    let [x, y, width, height]: [i32; 4] = numbers(flag, &text, "x,y,width,height, whole pixels")?;
    Ok(Some(Rect {
        x,
        y,
        width,
        height,
    }))
}

/// The colors given, `r,g,b` each, in the order given.
fn colors(flags: &FlagArgs) -> CliOutcome<Vec<[u8; 3]>> {
    flags
        .values(COLOR_FLAG)
        .iter()
        .map(|text| numbers::<u8, 3>(COLOR_FLAG, text, "r,g,b, each a whole number from 0 to 255"))
        .collect()
}

/// The `N` comma-separated numbers `text` gives `flag`, whose form is `form`: written without its
/// value `value_missing`, another count or anything that is no such number `wrong_type`.
fn numbers<T: std::str::FromStr, const N: usize>(
    flag: &str,
    text: &str,
    form: &str,
) -> CliOutcome<[T; N]> {
    let message = || format!("{flag} takes {form}; got {text}");
    if text == "true" {
        return Err(refused(flag, "value_missing", message()));
    }
    text.split(',')
        .map(|part| part.trim().parse::<T>().ok())
        .collect::<Option<Vec<_>>>()
        .and_then(|numbers| <[T; N]>::try_from(numbers).ok())
        .ok_or_else(|| refused(flag, "wrong_type", message()))
}

/// How far a pixel may be from a color on each channel.
fn tolerance(flags: &FlagArgs) -> CliOutcome<u8> {
    let given = whole(
        flags,
        TOLERANCE_FLAG,
        (0, u32::from(MAX_NEAR_TOLERANCE)),
        "how far a pixel may be from a color on each channel",
    )?;
    // Within 0 to 32.
    Ok(given.map_or(COLOR_PROBE_DEFAULT_TOLERANCE, |given| given as u8))
}

/// The base the rectangles are in, by its width and its height together; none without both.
fn base(flags: &FlagArgs) -> CliOutcome<Option<(u32, u32)>> {
    let side = LAYOUT_BOXES_FRAME_SIDE_RANGE_PX;
    let width = whole(flags, BASE_WIDTH_FLAG, side, "the base's width")?;
    let height = whole(flags, BASE_HEIGHT_FLAG, side, "the base's height")?;
    let missing = match (width, height) {
        (Some(width), Some(height)) => return Ok(Some((width, height))),
        (None, None) => return Ok(None),
        (None, Some(_)) => BASE_WIDTH_FLAG,
        (Some(_), None) => BASE_HEIGHT_FLAG,
    };
    Err(refused(
        missing,
        "required",
        format!("a base has a width and a height: give {BASE_WIDTH_FLAG} and {BASE_HEIGHT_FLAG}"),
    ))
}

/// `validation_failed` naming `flag` with its `problem`.
fn refused(flag: &str, problem: &str, message: String) -> CliError {
    CliError::usage(message).with_details(json!({"argument": flag, "argument_problem": problem}))
}
