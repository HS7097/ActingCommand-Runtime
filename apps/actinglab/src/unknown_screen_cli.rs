// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, item 20 (since 0.12.186;
//! `contracts/contained-page-observation.md`, "The offline trial"): `actinglab unknown-screen probe`,
//! the operation table's row `unknown-screen probe` (MCP `ac_unknown_screen_probe`), offline. Its
//! command line is parsed by its read list ([`UNKNOWN_SCREEN_PROBE_READS`]), every argument refused
//! before the game root or the frame is read, but for a display rule beside a game root that declares
//! its own display layout (since 0.12.188); the trial is the Lab's
//! (`actingcommand_lab::probe_unknown_screen`), its text read by the process's OCR provider. Nothing is
//! captured, pressed, sent, recorded or written.
//!
//! **The bound.** The answer holds the screen's whole text, which goes nowhere but into the answer.
//! The line actinglab prints for it is at most [`ANSWER_MAX_BYTES`], so that the MCP server hands it
//! on as it is, without the file it writes a longer answer to: over it, boxes go from the end of
//! `texts`, the bottom of the screen first, `texts_truncated` is true and `texts_total` still counts
//! every box ([`within_bound`]).

use super::lab2_cli::refuse_repeated_options;
use super::{CliError, CliOutcome, FlagArgs, GlobalOptions};
use crate::flag_args::reads::{FlagReads, ReadPart};
use actingcommand_lab::{LabOcr, UnknownScreenProbeRequest, probe_unknown_screen};
use actingcommand_recognition_pack::TemplateAllowance;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The command's words, its row's name.
const PROBE: &str = "unknown-screen probe";
/// The option of the saved frame.
const SCENE_FLAG: &str = "--scene";
/// The option of the game root.
const ROOT_FLAG: &str = "--root";
/// actinglab's global option of the server.
const SERVER_FLAG: &str = "--server";
/// The members of the answer the bound reads and writes.
const TEXTS: &str = "texts";
const TEXTS_TRUNCATED: &str = "texts_truncated";

/// The most bytes the line printed for the answer takes, its outcome included: with it as the one
/// copy in a `tools/call` result, or as its escaped text, that result stays within the MCP server's
/// 24 KiB.
pub(crate) const ANSWER_MAX_BYTES: usize = 16 * 1024;

/// The flags `unknown-screen probe` reads: the saved frame and the game root, and what the frame's
/// instance has of its own as `layout probe` takes it: the template allowance, the template variants
/// and the display rule; and, since 0.12.199, `--smoothed-retry` (`offline_rule::smoothed_retry`).
/// The server is actinglab's global `--server`. It takes no positional word.
pub(super) const UNKNOWN_SCREEN_PROBE_READS: FlagReads = FlagReads {
    row: PROBE,
    parts: &[
        &ReadPart {
            options: &[SCENE_FLAG, ROOT_FLAG],
            switches: &[super::offline_rule::SMOOTHED_RETRY_FLAG],
            refused: &[],
        },
        &super::readonly_cli::TEMPLATE_ALLOWANCE_READS,
        &super::offline_variants::TEMPLATE_VARIANTS_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
    ],
    positionals: &[],
};

/// actinglab's `unknown-screen <subcommand>`: `probe`.
pub(super) fn run_unknown_screen(
    subcommand: &str,
    global: &GlobalOptions,
    args: &[String],
) -> CliOutcome<Value> {
    match subcommand {
        "probe" => probe(global, args, super::offline_ocr::lab_ocr),
        other => Err(CliError::usage(format!(
            "unknown actinglab command: unknown-screen {other}"
        ))),
    }
}

/// `unknown-screen probe --scene <png> --root <game root> --server <server>
/// [--template-allowance-milli <n>] [--template-variants <name>[,<name>...]] [--factor-milli <n>]
/// [--anchor-area screen|safe_area] [--inset-left-px <n>] [--inset-top-px <n>]
/// [--inset-right-px <n>] [--inset-bottom-px <n>] [--smoothed-retry]`: every option given once, the
/// first three required (`required`; written without a value `value_missing`), the others as the
/// offline readers take them. The answer names the allowance and the variants when given, and says how
/// the trial compared (`smoothed_retry`). `ocr` is asked for the provider once every argument is
/// taken.
pub(crate) fn probe<'ocr>(
    global: &GlobalOptions,
    args: &[String],
    ocr: impl FnOnce() -> &'ocr LabOcr,
) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &UNKNOWN_SCREEN_PROBE_READS)?;
    refuse_repeated_options(&flags, PROBE, &[])?;
    let scene = named(
        flags.optional(SCENE_FLAG),
        SCENE_FLAG,
        "one saved frame, a PNG",
    )?;
    let root = named(
        flags.optional(ROOT_FLAG),
        ROOT_FLAG,
        "a game root, its directory named as its game",
    )?;
    let server = named(
        global.server.clone(),
        SERVER_FLAG,
        "the server whose feature package reads the frame",
    )?;
    let allowance = super::readonly_cli::template_allowance_option(&flags)?;
    let variants = super::offline_variants::template_variants_option(&flags)?;
    let (rule, rule_parts) = super::offline_rule::trial_rule(&flags)?;
    // The frame is required above, so there is always one to judge.
    let smoothed_retry = super::offline_rule::smoothed_retry(&flags, true)?;
    let answer = probe_unknown_screen(
        &UnknownScreenProbeRequest {
            scene: PathBuf::from(scene),
            root: PathBuf::from(root),
            server,
            rule,
            rule_parts,
            template_allowance: allowance.unwrap_or(TemplateAllowance::NONE),
            template_variants: variants.clone().unwrap_or_default(),
            smoothed_retry,
        },
        ocr(),
    )?;
    let answer = serde_json::to_value(answer)
        .map_err(|error| CliError::device(format!("failed to serialize the trial: {error}")))?;
    let answer = super::offline_rule::stating_smoothed_retry(Ok(answer), smoothed_retry)?;
    within_bound(super::offline_variants::answer_with_variants(
        super::readonly_cli::with_template_allowance(answer, allowance)?,
        variants.as_deref(),
    )?)
}

/// The value `given` of the option `flag`, which names `what`; refused when it is absent
/// (`required`) or written without its value (`value_missing`).
fn named(given: Option<String>, flag: &str, what: &str) -> CliOutcome<String> {
    let problem = match given {
        Some(value) if value != "true" && !value.is_empty() => return Ok(value),
        Some(_) => "value_missing",
        None => "required",
    };
    Err(
        CliError::usage(format!("{PROBE}: {flag} names {what}")).with_details(json!({
            "argument": flag,
            "argument_problem": problem,
        })),
    )
}

/// `answer` with the fewest boxes cut from the end of its `texts` with which the line printed for it
/// is within [`ANSWER_MAX_BYTES`], marked `texts_truncated` when any was; nothing else of it is cut.
fn within_bound(mut answer: Value) -> CliOutcome<Value> {
    let mut bytes = crate::cli_module::own_line::success(PROBE, answer.clone())
        .line
        .map(|line| line.to_string().len())
        .map_err(CliError::device)?;
    while bytes > ANSWER_MAX_BYTES {
        let Some(cut) = answer
            .get_mut(TEXTS)
            .and_then(Value::as_array_mut)
            .and_then(Vec::pop)
        else {
            break;
        };
        // The box and the comma beside it.
        bytes = bytes.saturating_sub(cut.to_string().len() + 1);
        answer[TEXTS_TRUNCATED] = json!(true);
    }
    Ok(answer)
}
